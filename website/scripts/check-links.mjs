import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { parse } from 'node-html-parser';

const websiteDir = resolve(import.meta.dirname, '..');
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
const parsedByFile = new Map();
const idsByFile = new Map();

function parseHtmlFile(filePath) {
  let doc = parsedByFile.get(filePath);
  if (!doc) {
    doc = parse(readFileSync(filePath, 'utf8'));
    parsedByFile.set(filePath, doc);
  }
  return doc;
}

function getIds(filePath) {
  let ids = idsByFile.get(filePath);
  if (!ids) {
    ids = new Set();
    for (const el of parseHtmlFile(filePath).querySelectorAll('[id]')) {
      const id = el.getAttribute('id');
      if (id) ids.add(id);
    }
    idsByFile.set(filePath, ids);
  }
  return ids;
}

function resolveTarget(pathname, sourceFile) {
  const decoded = decodeURIComponent(pathname);
  const baseDir = decoded.startsWith('/') ? outDir : dirname(sourceFile);
  const clean = decoded.replace(/^\//, '');
  const candidates = [
    join(baseDir, clean),
    join(baseDir, clean, 'index.html'),
    join(baseDir, `${clean}.html`),
  ];
  for (const c of candidates) {
    if (existsSync(c) && statSync(c).isFile()) return c;
  }
  return null;
}

function splitHref(raw) {
  const hashIdx = raw.indexOf('#');
  const beforeHash = hashIdx === -1 ? raw : raw.slice(0, hashIdx);
  const hash = hashIdx === -1 ? '' : raw.slice(hashIdx + 1);
  const queryIdx = beforeHash.indexOf('?');
  const pathname = queryIdx === -1 ? beforeHash : beforeHash.slice(0, queryIdx);
  return { pathname, hash };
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
  const doc = parseHtmlFile(file);
  for (const el of doc.querySelectorAll('[href], [src]')) {
    for (const attr of ['href', 'src']) {
      const raw = el.getAttribute(attr);
      if (
        !raw ||
        raw.startsWith('http://') ||
        raw.startsWith('https://') ||
        raw.startsWith('//') ||
        raw.startsWith('mailto:') ||
        raw.startsWith('data:') ||
        raw.startsWith('javascript:')
      ) {
        continue;
      }
      checked++;
      const { pathname, hash } = splitHref(raw);
      const targetFile = pathname ? resolveTarget(pathname, file) : file;
      if (!targetFile) {
        broken.push(`${rel} -> ${raw} (missing target)`);
        continue;
      }
      if (hash) {
        if (isErrorPage && hash === 'nd-page') continue;
        if (targetFile.endsWith('.html') && !getIds(targetFile).has(hash)) {
          broken.push(`${rel} -> ${raw} (missing #${hash})`);
        }
      }
    }
  }
}

if (broken.length) {
  console.error(`check-links.mjs: ${broken.length} broken link(s):\n${broken.slice(0, 30).join('\n')}`);
  process.exit(1);
}
console.log(`check-links.mjs: verified ${checked} links across ${htmlFiles.length} HTML pages (0 broken)`);
