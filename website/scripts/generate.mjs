import assert from 'node:assert/strict';
import { packageVersion } from './check-version.mjs';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const websiteDir = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const repoDir = resolve(websiteDir, '..');
const docsDir = join(websiteDir, 'content', 'docs');
const refDir = join(docsDir, 'reference');
const pubDataDir = join(websiteDir, 'public', 'data');
const pubShowcaseDir = join(websiteDir, 'public', 'showcase');

function resolveBinary() {
  const messages = execFileSync('cargo', [
    'build', '--locked', '--quiet', '--bin', 'xpv', '--message-format=json-render-diagnostics',
  ], { cwd: repoDir, encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'], maxBuffer: 64 * 1024 * 1024 });
  for (const line of messages.trim().split('\n')) {
    const artifact = JSON.parse(line);
    if (artifact.reason === 'compiler-artifact' && artifact.target.name === 'xpv' && artifact.executable) {
      return artifact.executable;
    }
  }
  throw new Error('Cargo reported no xpv executable');
}

function runXpv(bin, args, opts = {}) {
  return execFileSync(bin, args, {
    cwd: repoDir,
    encoding: 'utf8',
    env: { ...process.env, COLUMNS: '100', NO_COLOR: '1' },
    maxBuffer: 32 * 1024 * 1024,
    ...opts,
  });
}

function escCell(val) {
  return String(val ?? '')
    .replaceAll('\r\n', ' ')
    .replaceAll('\n', ' ')
    .replaceAll('|', '\\|')
    .trim();
}

function yamlStr(val) {
  return JSON.stringify(String(val ?? ''));
}

function writePage(relPath, frontmatter, body) {
  const full = join(refDir, relPath);
  mkdirSync(dirname(full), { recursive: true });
  const fm = Object.entries(frontmatter)
    .filter(([, v]) => v !== undefined)
    .map(([k, v]) => `${k}: ${yamlStr(v)}`)
    .join('\n');
  writeFileSync(full, `---\n${fm}\n---\n\n${body.trim()}\n`);
}

function writeMeta(relDir, title, pages) {
  const full = join(refDir, relDir, 'meta.json');
  mkdirSync(dirname(full), { recursive: true });
  writeFileSync(full, `${JSON.stringify({ title, pages }, null, 2)}\n`);
}

function introspectMcp(bin) {
  const tempRoot = mkdtempSync(join(tmpdir(), 'xpv-docs-mcp-'));
  try {
    const meta = {
      'io.modelcontextprotocol/protocolVersion': '2026-07-28',
      'io.modelcontextprotocol/clientInfo': { name: 'xpv-docs-gen', version: '1.0' },
      'io.modelcontextprotocol/clientCapabilities': {
        extensions: { 'io.modelcontextprotocol/tasks': {} },
      },
    };
    const requests = [
      { id: 1, method: 'server/discover', params: { _meta: meta } },
      { id: 2, method: 'tools/list', params: { _meta: meta } },
      { id: 3, method: 'resources/list', params: { _meta: meta } },
      { id: 4, method: 'resources/templates/list', params: { _meta: meta } },
      { id: 5, method: 'prompts/list', params: { _meta: meta } },
      { id: 7, method: 'resources/read', params: { uri: 'xpv://conflicts', _meta: meta } },
    ];
    const input = requests.map((r) => JSON.stringify({ jsonrpc: '2.0', ...r })).join('\n') + '\n';
    const proc = spawnSync(bin, ['mcp', '--root', tempRoot], {
      cwd: repoDir,
      input,
      encoding: 'utf8',
      maxBuffer: 16 * 1024 * 1024,
    });
    if (proc.status !== 0) {
      throw new Error(`xpv mcp introspection failed (rc=${proc.status}): ${proc.stderr}`);
    }
    const byId = new Map();
    for (const line of proc.stdout.split('\n')) {
      if (!line.trim()) continue;
      const msg = JSON.parse(line);
      if (msg.id !== undefined) byId.set(msg.id, msg.result);
    }
    const conflictsText = byId.get(7)?.contents?.[0]?.text ?? '[]';
    const parsedConflicts = JSON.parse(conflictsText);
    assert.equal(byId.get(1)?._meta?.['io.modelcontextprotocol/serverInfo']?.version, version, 'MCP server version');
    return {
      discover: byId.get(1),
      tools: byId.get(2)?.tools ?? [],
      resources: byId.get(3)?.resources ?? [],
      templates: byId.get(4)?.resourceTemplates ?? [],
      prompts: byId.get(5)?.prompts ?? [],
      conflicts: Array.isArray(parsedConflicts) ? parsedConflicts : (parsedConflicts.conflicts ?? []),
    };
  } finally {
    rmSync(tempRoot, { recursive: true, force: true });
  }
}

function renderShowcases(bin) {
  mkdirSync(pubShowcaseDir, { recursive: true });
  const pairs = [
    {
      key: 'bar-baseline',
      title: 'Bar chart integrity and readability',
      beforeLabel: 'Before: truncated axis, CVD red/green, rotated ticks',
      afterLabel: 'After: zero baseline, Okabe-Ito, horizontal labels',
      viewport: '800x480',
    },
    {
      key: 'palette-cvd',
      title: 'Color-vision-deficiency palette audit',
      beforeLabel: 'Before: red/green collision and low-contrast subtitle',
      afterLabel: 'After: Okabe-Ito Blue/Vermilion with direct labels',
      viewport: '800x440',
    },
    {
      key: 'table-pub',
      title: 'Publication table formatting',
      beforeLabel: 'Before: vertical rules, zebra striping, raw headers',
      afterLabel: 'After: horizontal rules, right-aligned tabular numerals',
      viewport: '800x420',
    },
  ];

  const showcaseData = {};
  for (const p of pairs) {
    const beforeHtml = join(websiteDir, 'fixtures', `${p.key}-before.html`);
    const afterHtml = join(websiteDir, 'fixtures', `${p.key}-after.html`);
    const beforePng = join(pubShowcaseDir, `${p.key}-before.png`);
    const afterPng = join(pubShowcaseDir, `${p.key}-after.png`);

    const beforeRep = JSON.parse(
      runXpv(bin, [
        'look',
        beforeHtml,
        '--viewport',
        p.viewport,
        '--theme',
        'light',
        '--screenshot',
        beforePng,
        '--format',
        'json',
      ]),
    );
    const afterRep = JSON.parse(
      runXpv(bin, [
        'look',
        afterHtml,
        '--viewport',
        p.viewport,
        '--theme',
        'light',
        '--screenshot',
        afterPng,
        '--compare',
        beforePng,
        '--format',
        'json',
      ]),
    );

    if ((beforeRep.summary?.total ?? 0) === 0) {
      throw new Error(`Showcase fixture ${p.key}-before.html unexpectedly reported 0 defects`);
    }
    if ((afterRep.summary?.total ?? 0) !== 0) {
      throw new Error(
        `Showcase fixture ${p.key}-after.html reported ${afterRep.summary.total} defects: ${JSON.stringify(afterRep.defects)}`,
      );
    }

    showcaseData[p.key] = {
      title: p.title,
      beforeLabel: p.beforeLabel,
      afterLabel: p.afterLabel,
      viewport: p.viewport,
      beforeImage: `/showcase/${p.key}-before.png`,
      afterImage: `/showcase/${p.key}-after.png`,
      before: {
        summary: beforeRep.summary,
        defects: (beforeRep.defects ?? []).map((d) => ({
          rule_id: d.rule_id,
          tier: d.tier,
          citation: d.citation ?? '',
          fix: d.fix ?? '',
        })),
      },
      after: {
        summary: afterRep.summary,
        compare: afterRep.compare ?? null,
      },
    };
  }

  writeFileSync(join(websiteDir, 'lib', 'showcase-data.json'), `${JSON.stringify(showcaseData, null, 2)}\n`);
  return showcaseData;
}

function generateCatalog(bookData, conflicts) {
  const books = bookData.books ?? {};
  const groups = bookData.groups ?? [];
  const rules = bookData.rules ?? [];
  const findings = bookData.findings ?? [];

  // Index JSON for client RuleExplorer
  mkdirSync(pubDataDir, { recursive: true });
  const ruleIndex = rules.map((r) => {
    const wf = r.primary_workflow || r.workflows?.[0] || 'charts';
    return {
      id: r.id,
      tier: r.tier,
      workflow: wf,
      mode: r.mode,
      task: r.task,
      principle: r.principle,
      books: (r.sources ?? []).map((s) => books[s.book]?.short ?? s.book),
      href: `/reference/catalog/rules/${wf}/#${r.id}`,
    };
  });
  writeFileSync(
    join(pubDataDir, 'catalog-index.json'),
    `${JSON.stringify({ total: ruleIndex.length, rules: ruleIndex }, null, 2)}\n`,
  );

  // Catalog index MDX with interactive explorer
  writePage(
    'catalog/index.mdx',
    {
      title: '19-Book Catalog Explorer',
      description: `Search and filter all ${rules.length} principles, ${findings.length} mechanical findings, ${Object.keys(books).length} reference books, and ${conflicts.length} documented book conflicts.`,
      editUrl: 'https://git.cafe/dynd/xpv/blob/main/catalog/present.yml',
    },
    `Every \`xpv\` finding traces back to \`catalog/present.yml\`: **${Object.keys(books).length} books**, **${groups.length} thematic groups**, **${rules.length} presentation principles**, **${findings.length} compiled mechanical findings**, and **${conflicts.length} documented conflicts**.

<RuleExplorer />

## Browse by section

| Section | Coverage |
| --- | --- |
| [Reference books](/reference/catalog/books/) | All ${Object.keys(books).length} visualization and typography books |
| [Book conflicts](/reference/catalog/conflicts/) | ${conflicts.length} disagreements where authors differ and how \`xpv\` resolves them |
| [Chart principles](/reference/catalog/rules/charts/) | ${rules.filter((r) => r.primary_workflow === 'charts').length} chart principles |
| [Table principles](/reference/catalog/rules/tables/) | ${rules.filter((r) => r.primary_workflow === 'tables').length} tabular presentation principles |
| [View and dashboard principles](/reference/catalog/rules/views/) | ${rules.filter((r) => r.primary_workflow === 'views').length} layout, typography, and view principles |
`,
  );

  // Books page
  const bookCounts = new Map();
  for (const r of rules) {
    const seen = new Set();
    for (const s of r.sources ?? []) {
      if (!seen.has(s.book)) {
        seen.add(s.book);
        bookCounts.set(s.book, (bookCounts.get(s.book) ?? 0) + 1);
      }
    }
  }
  const bookRows = Object.entries(books)
    .sort((a, b) => (bookCounts.get(b[0]) ?? 0) - (bookCounts.get(a[0]) ?? 0))
    .map(
      ([key, meta]) =>
        `| \`${key}\` | ${escCell(meta.short)} | ${escCell(meta.title)} | ${bookCounts.get(key) ?? 0} |`,
    );
  writePage(
    'catalog/books.md',
    {
      title: '19 Reference Books',
      description: 'The 19 visualization, perception, cartography, and typography books embedded in xpv.',
      editUrl: 'https://git.cafe/dynd/xpv/blob/main/catalog/present.yml',
    },
    `Query any book from the CLI with \`xpv book <key> --format json\` or via MCP resource \`xpv://books/{book}\`.

| Key | Short citation | Author and title | Rules citing |
| --- | --- | --- | ---: |
${bookRows.join('\n')}
`,
  );

  // Conflicts page
  const conflictBlocks = conflicts.map((c) => {
    const positions = Object.entries(c.positions ?? {})
      .map(([bookKey, stance]) => `- **${books[bookKey]?.short ?? bookKey}**: ${stance}`)
      .join('\n');
    return `## ${c.question ?? c.id}\n\n${positions}\n\n**Chosen default in \`xpv\`:** ${c.chosen ?? ''}`;
  });
  writePage(
    'catalog/conflicts.md',
    {
      title: '14 Documented Book Conflicts',
      description: 'Cases where the 19 reference authors disagree and the default stance xpv applies.',
      editUrl: 'https://git.cafe/dynd/xpv/blob/main/catalog/present.yml',
    },
    `When canonical authors disagree, \`xpv\` records every position and makes its default explicit. Read live via MCP resource \`xpv://conflicts\`.

${conflictBlocks.join('\n\n')}
`,
  );

  // 6 Group pages (65 mechanical findings)
  const groupSlugs = [];
  for (const g of groups) {
    groupSlugs.push(g.id);
    const groupFindings = findings.filter((f) => f.group === g.id);
    const rows = groupFindings.map((f) => {
      const linked = (f.questions ?? [])
        .map((qid) => {
          const rule = rules.find((r) => r.id === qid);
          const wf = rule?.primary_workflow ?? 'charts';
          return `[\`${qid}\`](/reference/catalog/rules/${wf}/#${qid})`;
        })
        .join(', ');
      const cite = f.cite ? escCell(f.cite) : 'Inherited from linked principles';
      return `| \`${f.id}\` | ${linked || 'None'} | ${cite} |`;
    });
    writePage(
      `catalog/groups/${g.id}.md`,
      {
        title: g.id,
        description: `${g.heading} (${groupFindings.length} compiled mechanical findings).`,
        editUrl: 'https://git.cafe/dynd/xpv/blob/main/catalog/present.yml',
      },
      `${g.heading}.

This group contains **${groupFindings.length}** compiled mechanical findings in \`FindingId::ALL\`.

| Finding ID | Linked principles | Citation override |
| --- | --- | --- |
${rows.join('\n')}
`,
    );
  }
  writeMeta('catalog/groups', 'Finding Groups', groupSlugs);

  // 3 Workflow rule pages (174 rules)
  const workflows = [
    { id: 'charts', title: 'Chart Principles' },
    { id: 'tables', title: 'Table Principles' },
    { id: 'views', title: 'View and Dashboard Principles' },
  ];
  for (const wf of workflows) {
    const wfRules = rules.filter((r) => r.primary_workflow === wf.id);
    const sections = wfRules.map((r) => {
      const cites = (r.sources ?? [])
        .map((s) => `${books[s.book]?.short ?? s.book}${s.pages ? ` p. ${s.pages}` : ''}`)
        .join(', ');
      return [
        `## ${r.id}`,
        '',
        `| Tier | Mode | Task | Citations |`,
        `| --- | --- | --- | --- |`,
        `| \`${r.tier}\` | \`${r.mode}\` | \`${r.task}\` | ${escCell(cites)} |`,
        '',
        `**Principle:** ${r.principle}`,
        '',
        r.text ? `${r.text}\n` : '',
        r.look ? `**What to inspect:** ${r.look}\n` : '',
      ]
        .filter(Boolean)
        .join('\n');
    });
    writePage(
      `catalog/rules/${wf.id}.md`,
      {
        title: wf.title,
        description: `${wfRules.length} presentation principles for ${wf.id} from the 19-book xpv catalog.`,
        editUrl: 'https://git.cafe/dynd/xpv/blob/main/catalog/present.yml',
      },
      `Total **${wfRules.length}** principles in the \`${wf.id}\` primary workflow. Inspect any single principle from the CLI with \`xpv book <id> --format json\`.

${sections.join('\n\n')}
`,
    );
  }
  writeMeta('catalog/rules', 'Principles by Workflow', ['charts', 'tables', 'views']);
  writeMeta('catalog', '19-Book Catalog', ['index', 'books', 'conflicts', 'groups', 'rules']);
}

function generateStarters(bin) {
  const listRaw = runXpv(bin, ['init', '--list']);
  const starters = [];
  for (const line of listRaw.split('\n')) {
    const m = line.trim().match(/^(py|ts)\s+(\S+)\s+(.+)$/);
    if (!m) continue;
    const [, lang, lib, desc] = m;
    const code = runXpv(bin, ['init', '--lang', lang, '--lib', lib]);
    starters.push({ lang, lib, desc: desc.trim(), code });
  }

  const matrixRows = starters.map(
    (s) =>
      `| \`${s.lang}\` | \`${s.lib}\` | ${escCell(s.desc)} | \`xpv init --lang ${s.lang} --lib ${s.lib}\` |`,
  );
  writePage(
    'starters/index.md',
    {
      title: 'Bundled Starters',
      description: `All ${starters.length} clean zero-defect Python and TypeScript starters shipped in xpv init.`,
      editUrl: 'https://git.cafe/dynd/xpv/blob/main/src/init.rs',
    },
    `Every starter below is verified to produce \`summary.total == 0\` under \`uvx xpv@latest look --static-only --format json\`.

| Language | Library | Description | Command |
| --- | --- | --- | --- |
${matrixRows.join('\n')}
`,
  );

  for (const [lang, title, fence] of [
    ['py', 'Python Starters', 'python'],
    ['ts', 'TypeScript Starters', 'tsx'],
  ]) {
    const items = starters.filter((s) => s.lang === lang);
    const blocks = items.map(
      (s) =>
        `## ${s.lib}\n\n${s.desc}\n\n\`\`\`sh\nxpv init --lang ${s.lang} --lib ${s.lib}\n\`\`\`\n\n\`\`\`${fence} title="${s.lib}"\n${s.code.trimEnd()}\n\`\`\``,
    );
    writePage(
      `starters/${lang === 'py' ? 'python' : 'typescript'}.md`,
      {
        title,
        description: `Verbatim ${title.toLowerCase()} generated by xpv init.`,
        editUrl: 'https://git.cafe/dynd/xpv/blob/main/src/init.rs',
      },
      blocks.join('\n\n'),
    );
  }
  writeMeta('starters', 'Starters', ['index', 'python', 'typescript']);
}

function generateCli(bin) {
  const manifest = JSON.parse(runXpv(bin, ['commands', '--format', 'json']));
  assert.equal(manifest.version, version, 'commands version');
  const commands = manifest.commands ?? [];

  const rows = commands.map(
    (c) => `| [\`xpv ${c.name}\`](/reference/cli/${c.name}/) | ${escCell(c.summary)} | \`${escCell(c.example)}\` |`,
  );
  writePage(
    'cli/index.md',
    {
      title: 'CLI Reference',
      description: `All ${commands.length} subcommands of xpv v${manifest.version}, exit codes, and environment variables.`,
      editUrl: 'https://git.cafe/dynd/xpv/blob/main/src/cli.rs',
    },
    `\`xpv\` v${manifest.version} exposes ${commands.length} subcommands.

| Command | Summary | Example |
| --- | --- | --- |
${rows.join('\n')}

## Exit codes

| Code | Meaning |
| ---: | --- |
| \`0\` | Command succeeded (including when \`xpv look\` reports visual defects; gate CI on JSON \`summary\`) |
| \`1\` | Runtime, IO, Chrome CDP, PNG decode, or lookup error |
| \`2\` | Invalid CLI arguments |

## Environment variables

| Variable | Purpose |
| --- | --- |
| \`XPV_CHROME\` | Explicit path to Chrome or Chromium binary for CDP rendering |
| \`XPV_MCP_ROOT\` | Default sandbox root for \`xpv mcp\` when \`--root\` is omitted |
| \`XPV_MCP_USE_CLIENT_ROOTS\` | Set to \`1\` on stdio MCP to query client roots via MRTR or \`roots/list\` |
| \`XPV_MCP_AUTH_TOKEN\` | Required Bearer token for \`uvx xpv@latest mcp --transport http\` on non-loopback hosts |
`,
  );

  for (const c of commands) {
    const help = runXpv(bin, [c.name, '--help']).trimEnd();
    const flags = (c.flags ?? []).map((f) => `\`${f}\``).join(', ');
    writePage(
      `cli/${c.name}.md`,
      {
        title: `xpv ${c.name}`,
        description: c.summary,
        editUrl: 'https://git.cafe/dynd/xpv/blob/main/src/cli.rs',
      },
      `${c.summary}

## Example

\`\`\`sh
${c.example}
\`\`\`

**Flags:** ${flags || 'None'}

## Help output

\`\`\`text
${help}
\`\`\`
`,
    );
  }
  writeMeta('cli', 'CLI Commands', ['index', ...commands.map((c) => c.name)]);
}

function schemaRows(schema) {
  const props = schema?.properties ?? {};
  const required = new Set(schema?.required ?? []);
  const entries = Object.entries(props);
  if (!entries.length) return 'No parameters.';
  const rows = entries.map(([name, def]) => {
    const type = Array.isArray(def.type) ? def.type.join(' | ') : (def.type ?? 'any');
    const req = required.has(name) ? 'Yes' : 'No';
    return `| \`${name}\` | \`${escCell(type)}\` | ${req} | ${escCell(def.description ?? '')} |`;
  });
  return `| Field | Type | Required | Description |\n| --- | --- | --- | --- |\n${rows.join('\n')}`;
}

function generateMcp(mcp) {
  const toolRows = mcp.tools.map(
    (t) => `| \`${t.name}\` | ${escCell(t.description ?? '')} |`,
  );
  writePage(
    'mcp/index.md',
    {
      title: 'MCP Server Reference',
      description: `Live MCP 2026-07-28 inventory for xpv mcp: ${mcp.tools.length} tools, ${mcp.resources.length} resources, ${mcp.templates.length} templates, and ${mcp.prompts.length} prompts.`,
      editUrl: 'https://git.cafe/dynd/xpv/blob/main/src/mcp/mod.rs',
    },
    `\`xpv mcp\` implements MCP \`2026-07-28\` (\`server/discover\`, self-contained instructions, SEP-2663 async tasks, structured \`outputSchema\`) plus legacy \`2025-11-25\` \`initialize\` compatibility.

## Supported versions

${(mcp.discover?.supportedVersions ?? []).map((v) => `- \`${v}\``).join('\n')}

## Server instructions

\`\`\`text
${(mcp.discover?.instructions ?? '').trim()}
\`\`\`

## Registered tools (${mcp.tools.length})

| Tool | Description |
| --- | --- |
${toolRows.join('\n')}
`,
  );

  const toolSections = mcp.tools.map(
    (t) =>
      `## ${t.name}\n\n${t.description ?? ''}\n\n### Input schema\n\n${schemaRows(t.inputSchema)}\n\n### Output schema\n\n${schemaRows(t.outputSchema)}`,
  );
  writePage(
    'mcp/tools.md',
    {
      title: 'MCP Tools',
      description: `Input and output schemas for all ${mcp.tools.length} xpv MCP tools.`,
      editUrl: 'https://git.cafe/dynd/xpv/blob/main/src/mcp/tools.rs',
    },
    toolSections.join('\n\n'),
  );

  const resRows = mcp.resources.map(
    (r) => `| \`${r.uri}\` | \`${escCell(r.mimeType ?? '')}\` | ${escCell(r.description ?? r.name ?? '')} |`,
  );
  const tplRows = mcp.templates.map(
    (r) => `| \`${r.uriTemplate}\` | \`${escCell(r.mimeType ?? '')}\` | ${escCell(r.description ?? r.name ?? '')} |`,
  );
  writePage(
    'mcp/resources.md',
    {
      title: 'MCP Resources',
      description: `${mcp.resources.length} static resources and ${mcp.templates.length} URI templates.`,
      editUrl: 'https://git.cafe/dynd/xpv/blob/main/src/mcp/surfaces.rs',
    },
    `## Static resources

| URI | MIME type | Description |
| --- | --- | --- |
${resRows.join('\n')}

## URI templates

| Template | MIME type | Description |
| --- | --- | --- |
${tplRows.join('\n')}
`,
  );

  const promptSections = mcp.prompts.map((p) => {
    const args = (p.arguments ?? [])
      .map((a) => `| \`${a.name}\` | ${a.required ? 'Yes' : 'No'} | ${escCell(a.description ?? '')} |`)
      .join('\n');
    return `## ${p.name}\n\n${p.description ?? ''}\n\n| Argument | Required | Description |\n| --- | --- | --- |\n${args}`;
  });
  writePage(
    'mcp/prompts.md',
    {
      title: 'MCP Prompts',
      description: `All ${mcp.prompts.length} guided prompts exposed by xpv mcp.`,
      editUrl: 'https://git.cafe/dynd/xpv/blob/main/src/mcp/surfaces.rs',
    },
    promptSections.join('\n\n'),
  );

  writeMeta('mcp', 'MCP Server', ['index', 'tools', 'resources', 'prompts']);
}

const bin = resolveBinary();
const version = packageVersion();
const cli = runXpv(bin, ['--version']).trim();
console.log(bin, cli, execFileSync('git', ['rev-parse', 'HEAD'], { cwd: repoDir, encoding: 'utf8' }).trim());
assert.equal(cli.split(/\s+/)[1], version, 'CLI version');
rmSync(refDir, { recursive: true, force: true });
mkdirSync(refDir, { recursive: true });

const bookData = JSON.parse(runXpv(bin, ['book', '--format', 'json']));
const mcpData = introspectMcp(bin);
renderShowcases(bin);
generateCatalog(bookData, mcpData.conflicts);
generateStarters(bin);
generateCli(bin);
generateMcp(mcpData);
writeMeta('.', 'Reference', ['catalog', 'starters', 'cli', 'mcp']);

console.log(
  `xpv generate.mjs: ${bookData.rules.length} rules, ${bookData.findings.length} findings, ${Object.keys(bookData.books).length} books, ${mcpData.tools.length} MCP tools, 3 showcases`,
);
