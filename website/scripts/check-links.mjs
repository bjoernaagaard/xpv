import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const websiteDir = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const outDir = join(websiteDir, 'out');
const SKIP_DIRS = new Set(['_next', 'api', 'llms.mdx']);

function walkHtml(dir, acc = []) {
  for (const name of readdirSync(dir)) {
    const full = join(dir, name);
    const st = statSync(full);
    if (st.isDirectory()) {
      if (!SKIP_DIRS.has(name)) walkHtml(full, acc);
    } else if (name.endsWith('.html')) {
      acc.push(full);
    }
  }
  return acc;
}

const htmlFiles = walkHtml(outDir);
const idsByFile = new Map();

function getIds(filePath) {
  if (!idsByFile.has(filePath)) {
    const html = readFileSync(filePath, 'utf8');
    const ids = new Set();
    for (const m of html.matchAll(/\bid="([^"]+)"/g)) {
      ids.add(m[1]);
    }
    idsByFile.set(filePath, ids);
  }
  return idsByFile.get(filePath);
}

function resolveTarget(pathname) {
  const clean = decodeURIComponent(pathname).replace(/^\//, '');
  const candidates = [
    join(outDir, clean),
    join(outDir, clean, 'index.html'),
    join(outDir, `${clean}.html`),
  ];
  for (const c of candidates) {
    if (existsSync(c) && statSync(c).isFile()) return c;
  }
  return null;
}

let checked = 0;
const broken = [];

for (const file of htmlFiles) {
  const rel = file.slice(outDir.length);
  const isErrorPage =
    rel === '/404.html' ||
    rel === '/404/index.html' ||
    rel === '/_not-found.html' ||
    rel === '/_not-found/index.html';
  const html = readFileSync(file, 'utf8');
  for (const m of html.matchAll(/(?<![a-zA-Z0-9_-])(?:href|src)="([^"]+)"/g)) {
    const raw = m[1];
    if (
      !raw ||
      raw.startsWith('http://') ||
      raw.startsWith('https://') ||
      raw.startsWith('mailto:') ||
      raw.startsWith('data:') ||
      raw.startsWith('javascript:')
    ) {
      continue;
    }
    checked++;
    const [rawPath, rawHash] = raw.split('#');
    const targetFile = rawPath ? resolveTarget(rawPath) : file;
    if (!targetFile) {
      broken.push(`${rel} -> ${raw} (missing target)`);
      continue;
    }
    if (rawHash) {
      if (isErrorPage && rawHash === 'nd-page') continue;
      if (targetFile.endsWith('.html') && !getIds(targetFile).has(rawHash)) {
        broken.push(`${rel} -> ${raw} (missing #${rawHash})`);
      }
    }
  }
}

if (broken.length) {
  console.error(`check-links.mjs: ${broken.length} broken link(s):\n${broken.slice(0, 30).join('\n')}`);
  process.exit(1);
}
console.log(`check-links.mjs: verified ${checked} links across ${htmlFiles.length} HTML pages (0 broken)`);
