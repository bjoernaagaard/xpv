// Gap: enforces uvx xpv@latest launch strings, mcp.json args, and live PyPI/HTML version badge parity across docs; no off-the-shelf tool checks CLI launch conventions plus rendered docs badges.
// Upstream: https://github.com/renovatebot/renovate
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { parse } from 'node-html-parser';

const root = resolve(import.meta.dirname, '../..');
const tool = 'xpv';
const reference = '/reference/cli/';
const run = (program, args) => execFileSync(program, args, { cwd: root, encoding: 'utf8' }).trim();

export function packageVersion() {
  const metadata = JSON.parse(run('cargo', ['metadata', '--locked', '--no-deps', '--format-version', '1']));
  return metadata.packages.find(pkg => pkg.name === tool).version;
}

function checkLaunches() {
  const files = run('git', ['ls-files', '-z', 'README.md', 'skills/**/*.md', 'website/**/*.md', 'website/**/*.mdx']).split('\0');
  for (const file of files.filter(Boolean)) {
    const lines = readFileSync(resolve(root, file), 'utf8').split('\n');
    for (const [i, line] of lines.entries()) {
      if (/\bxp[dov]@\d|\buvx\s+xp[dov]\b(?!@latest\b)|^(?:\$ )?xp[dov] (?:check|fix|audit|find|look|quest|workflow|provider|mcp|sidecar|commands|catalog|book|init|map|plan|apply-plan|equiv|skill|index|completions)\b/.test(line)) {
        throw new Error(`Invalid launch in ${file}:${i + 1}. Use uvx <tool>@latest for ${line}`);
      }
    }
  }
  const server = JSON.parse(readFileSync(resolve(root, 'mcp.json'), 'utf8')).mcpServers[tool];
  assert.equal(server.command, 'uvx');
  assert.deepEqual(server.args, ['--python', '>=3.10', tool + '@latest', 'mcp']);
}

function checkPage(html, path, version) {
  const doc = parse(html);
  const page = 'https://' + tool + '.dynd.ai' + path;
  const badges = doc.querySelectorAll('a[href="/"] span').filter(span => span.previousElementSibling?.text === tool);
  assert.ok(badges.length, page + ': missing version badge');
  for (const badge of badges) assert.equal(badge.text.trim(), 'v' + version, page + ': version badge expected v' + version + ', got ' + badge.text.trim());
  if (path === reference) {
    const mentions = doc.querySelectorAll('p').flatMap(p =>
      [...p.text.matchAll(new RegExp('\\b' + tool + ' v?(\\d+\\.\\d+\\.\\d+[^\\s,)]*)', 'g'))].map(m => m[1].replace(/\.$/, '')));
    assert.ok(mentions.length, page + ': missing product version');
    for (const value of mentions) assert.equal(value, version, page + ': product version expected ' + version + ', got ' + value);
  }
}

async function publishedVersion() {
  const response = await fetch('https://pypi.org/pypi/' + tool + '/json', {
    headers: { 'Cache-Control': 'no-cache' }, signal: AbortSignal.timeout(15000),
  });
  assert.ok(response.ok, 'PyPI returned HTTP ' + response.status);
  const { info } = await response.json();
  const launched = run('uvx', ['--python', '>=3.10', tool + '@latest', '--version']);
  assert.equal(launched.split(/\s+/)[1], info.version, tool + ' PyPI ' + info.version + ', uvx reported ' + launched);
  return info.version;
}

async function main() {
  const { values } = parseArgs({ options: {
    source: { type: 'boolean' }, live: { type: 'boolean' }, release: { type: 'boolean' },
  } });
  if (values.source) {
    checkLaunches();
  } else {
    const version = values.live ? await publishedVersion() : packageVersion();
    if (values.release) assert.equal(version, packageVersion(), 'Published version differs from release');
    for (const path of ['/', reference]) {
      const url = 'https://' + tool + '.dynd.ai' + path;
      if (values.live) {
        for (const headers of [{ 'Cache-Control': 'no-cache' }, {}]) {
          const response = await fetch(url, { headers, signal: AbortSignal.timeout(15000) });
          assert.ok(response.ok, url + ': HTTP ' + response.status);
          checkPage(await response.text(), path, version);
        }
      } else {
        checkPage(readFileSync(root + '/website/out' + path + 'index.html', 'utf8'), path, version);
      }
    }
    console.log(tool, version, values.live ? 'public pages verified' : 'built pages verified');
  }
}

if (import.meta.main) main().catch(error => {
  console.error(tool, error.message);
  process.exitCode = 1;
});
