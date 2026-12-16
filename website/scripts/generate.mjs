// Gap: generates Fumadocs MDX pages and showcase captures directly from the compiled xpv CLI/MCP outputs; Fumadocs has no built-in Rust CLI/MCP doc generator.
// Upstream: https://github.com/fuma-nama/fumadocs
import assert from 'node:assert/strict';
import { packageVersion } from './check-version.mjs';
import { execFileSync, spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';

const websiteDir = resolve(import.meta.dirname, '..');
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

function introspectMcp(bin, version) {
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
      { id: 6, method: 'resources/read', params: { uri: 'xpv://starters', _meta: meta } },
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
    const startersText = byId.get(6)?.contents?.[0]?.text ?? '[]';
    const parsedStarters = JSON.parse(startersText);
    assert.equal(byId.get(1)?._meta?.['io.modelcontextprotocol/serverInfo']?.version, version, 'MCP server version');
    return {
      discover: byId.get(1),
      tools: byId.get(2)?.tools ?? [],
      resources: byId.get(3)?.resources ?? [],
      templates: byId.get(4)?.resourceTemplates ?? [],
      prompts: byId.get(5)?.prompts ?? [],
      starters: Array.isArray(parsedStarters) ? parsedStarters : [],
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
          severity: d.severity,
          standards: d.standards ?? [],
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

function generateCatalog(catalogData) {
  const profiles = catalogData.profiles ?? [];
  const groups = catalogData.groups ?? [];
  const rules = catalogData.rules ?? [];
  const mechanicalCount = rules.filter((r) => r.mode === 'mechanical' || r.mode === 'hybrid').length;
  const checklistCount = rules.filter((r) => r.mode === 'checklist').length;

  mkdirSync(pubDataDir, { recursive: true });
  const ruleIndex = rules.map((r) => ({
    id: r.id,
    severity: r.severity,
    group: r.group,
    mode: r.mode,
    profiles: r.profiles ?? [],
    surfaces: r.surfaces ?? [],
    invariant: r.invariant,
    standards: r.standards ?? [],
    href: `/reference/catalog/groups/${r.group}/#${r.id}`,
  }));
  writeFileSync(
    join(pubDataDir, 'catalog-index.json'),
    `${JSON.stringify({ total: ruleIndex.length, rules: ruleIndex }, null, 2)}\n`,
  );

  const groupOverviewRows = groups.map((g) => {
    const groupRules = rules.filter((r) => r.group === g.id);
    const mech = groupRules.filter((r) => r.mode !== 'checklist').length;
    const chk = groupRules.length - mech;
    return `| [\`${g.id}\`](/reference/catalog/groups/${g.id}/) | ${escCell(g.heading)} | ${mech} mechanical + ${chk} checklist |`;
  });

  writePage(
    'catalog/index.mdx',
    {
      title: 'v2 Ruleset Explorer',
      description: `Search and filter all ${rules.length} original xpv v2 rules (${mechanicalCount} mechanical + ${checklistCount} checklist) across ${groups.length} groups and ${profiles.length} surface profiles.`,
      editUrl: 'https://git.cafe/dynd/xpv/blob/main/catalog/rules.yml',
    },
    `Every \`xpv\` v2 diagnostic traces back to \`catalog/rules.yml\` (\`schema_version: 2\`): **${rules.length} original MIT-clean rules** (**${mechanicalCount}** compiled mechanical findings in \`FindingId::ALL\` and **${checklistCount}** review checklist rules) organized across **${groups.length} groups** and **${profiles.length} surface profiles**.

<RuleExplorer />

## Browse by group

| Group | Focus | Coverage |
| --- | --- | --- |
${groupOverviewRows.join('\n')}
`,
  );

  const profileRows = profiles.map((p) => {
    const count = rules.filter((r) => (r.profiles ?? []).includes(p.id)).length;
    return `| \`${p.id}\` | ${escCell(p.summary)} | ${count} |`;
  });
  writePage(
    'catalog/profiles.md',
    {
      title: 'Surface Profiles',
      description: 'How dashboard, publication, and table profiles control rule applicability in xpv look.',
      editUrl: 'https://git.cafe/dynd/xpv/blob/main/catalog/rules.yml',
    },
    `Pass \`--profile auto|dashboard|publication|table\` to \`xpv look\` (or \`profile\` to MCP \`look_inspect\`) to scope checks to the surface you are building. Under \`auto\`, tables without charts resolve to \`table\`, multi-card or interactive web app shells resolve to \`dashboard\`, and standalone figures resolve to \`publication\`.

| Profile | Surface | Active rules |
| --- | --- | ---: |
${profileRows.join('\n')}
`,
  );

  const groupSlugs = [];
  for (const g of groups) {
    groupSlugs.push(g.id);
    const groupRules = rules.filter((r) => r.group === g.id);
    const sections = groupRules.map((r) => {
      const profs = (r.profiles ?? []).map((p) => `\`${p}\``).join(', ');
      const surfs = (r.surfaces ?? []).map((s) => `\`${s}\``).join(', ');
      const stds = (r.standards ?? []).join(', ') || '—';
      return [
        `## ${r.id}`,
        '',
        '| Severity | Mode | Profiles | Surfaces | Standards |',
        '| --- | --- | --- | --- | --- |',
        `| \`${r.severity}\` | \`${r.mode}\` | ${profs} | ${surfs} | ${escCell(stds)} |`,
        '',
        `**Invariant:** ${r.invariant}`,
        '',
        `**Why:** ${r.why}`,
        '',
        `**Measure:** ${r.measure}`,
        '',
        `**Fix:** ${r.fix}`,
      ].join('\n');
    });
    writePage(
      `catalog/groups/${g.id}.md`,
      {
        title: g.id,
        description: `${g.heading} (${groupRules.length} rules).`,
        editUrl: 'https://git.cafe/dynd/xpv/blob/main/catalog/rules.yml',
      },
      `${g.heading}.

Inspect any single rule from the CLI with \`uvx xpv@latest rules <id> --format json\` or via MCP \`rule_lookup\` / \`xpv://rules/{id}\`.

${sections.join('\n\n')}
`,
    );
  }
  writeMeta('catalog/groups', 'Rule Groups', groupSlugs);
  writeMeta('catalog', 'Ruleset Catalog', ['index', 'profiles', 'groups']);
}

function generateStarters(bin, starterSummaries) {
  assert.ok(starterSummaries.length > 0, 'MCP xpv://starters returned no starters');
  const starters = starterSummaries.map((s) => ({
    lang: s.lang,
    lib: s.lib,
    desc: String(s.summary ?? '').trim(),
    code: runXpv(bin, ['init', '--lang', s.lang, '--lib', s.lib]),
  }));

  const matrixRows = starters.map(
    (s) =>
      `| \`${s.lang}\` | \`${s.lib}\` | ${escCell(s.desc)} | \`uvx xpv@latest init --lang ${s.lang} --lib ${s.lib}\` |`,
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
        `## ${s.lib}\n\n${s.desc}\n\n\`\`\`sh\nuvx xpv@latest init --lang ${s.lang} --lib ${s.lib}\n\`\`\`\n\n\`\`\`${fence} title="${s.lib}"\n${s.code.trimEnd()}\n\`\`\``,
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

function generateCli(bin, version) {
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
| \`0\` | Command succeeded (without \`--fail-on\`, \`uvx xpv@latest look\` exits \`0\` even when visual defects are reported; with \`--fail-on <severity>\`, exits \`0\` only when the surface was evaluated with no defects at or above \`<severity>\`) |
| \`1\` | Runtime, IO, Chrome CDP, PNG decode, or lookup error, or \`--fail-on <severity>\` gate failure (defect at or above \`<severity>\`, or no rule applied to the inspected surface) |
| \`2\` | Invalid CLI arguments |

## Environment variables

| Variable | Purpose |
| --- | --- |
| \`XPV_CHROME\` | Explicit path to Chrome or Chromium binary for CDP rendering |
| \`XPV_MCP_ROOT\` | Default sandbox root for \`uvx xpv@latest mcp\` when \`--root\` is omitted |
| \`XPV_MCP_USE_CLIENT_ROOTS\` | Set to \`1\` on stdio MCP to query client roots via MRTR or \`roots/list\` |
| \`XPV_MCP_AUTH_TOKEN\` | Required Bearer token for \`uvx xpv@latest mcp --transport http\` on non-loopback hosts or with non-loopback \`XPV_MCP_ALLOWED_HOSTS\` |
| \`XPV_MCP_ALLOWED_HOSTS\` | Comma-separated extra \`Host\` header allow-list for \`--transport http\` DNS-rebinding checks |
| \`XPV_MCP_ALLOWED_ORIGINS\` | Comma-separated extra \`Origin\` header allow-list for \`--transport http\` browser/CORS checks |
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

const catalogData = JSON.parse(runXpv(bin, ['rules', '--format', 'json']));
const mcpData = introspectMcp(bin, version);
const showcaseData = renderShowcases(bin);
generateCatalog(catalogData);
generateStarters(bin, mcpData.starters);
generateCli(bin, version);
generateMcp(mcpData);
writeMeta('.', 'Reference', ['catalog', 'starters', 'cli', 'mcp']);

console.log(
  `xpv generate.mjs: ${catalogData.rules.length} rules, ${catalogData.groups.length} groups, ${catalogData.profiles.length} profiles, ${mcpData.tools.length} MCP tools, ${Object.keys(showcaseData).length} showcases`,
);
