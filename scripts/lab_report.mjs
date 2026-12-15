// Render the xpv lab progress site: crisp 2x figure screenshots plus a finding x backend matrix.
// Usage: node scripts/lab_report.mjs [--run <dir>] [--base <url>] [--out <dir>] [--tabs <n>]
import { spawn } from "node:child_process";
import { accessSync, constants, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { delimiter, join, resolve } from "node:path";
import { parseArgs } from "node:util";

const STATE = join(process.env.XDG_STATE_HOME || join(homedir(), ".local/state"), "xpv-lab");
const DEFAULT_BASE = process.env.XPV_LAB_BASE || "http://127.0.0.1:3023";
const DEFAULT_OUT = process.env.XPV_LAB_REPORT_OUT || join(STATE, "report");

const { values: opts } = parseArgs({
  options: {
    run: { type: "string" },
    base: { type: "string", default: DEFAULT_BASE },
    out: { type: "string", default: DEFAULT_OUT },
    tabs: { type: "string", default: "6" },
  },
});
const BASE = opts.base.replace(/\/$/, "");
const OUT = resolve(opts.out);
const TABS = Math.max(1, Number(opts.tabs) || 6);
const QUIET_MS = 500;
const QUIET_CAP_MS = 10_000;
const TAB_TIMEOUT_MS = 30_000;
const PAD = 16;

const BACKENDS = ["vega-svg", "vega-canvas", "plotly", "echarts", "observable-plot", "matplotlib-svg", "matplotlib-png", "great-tables", "html-table"];
const RUN_DIR_RE = /^\d{8}T\d{6}(?:-\d+-\d+)?$/;

function isExecutableFile(candidate) {
  try {
    accessSync(candidate, constants.X_OK);
    return true;
  } catch {
    return false;
  }
}

/** Resolves the Chrome binary from XPV_CHROME, PATH, or mise chrome-for-testing fallback. */
function resolveChromeBinary() {
  if (process.env.XPV_CHROME?.trim()) return process.env.XPV_CHROME.trim();
  const pathDirs = (process.env.PATH || "").split(delimiter).filter(Boolean);
  for (const name of ["chrome", "google-chrome", "chromium", "chromium-browser"]) {
    for (const dir of pathDirs) {
      const full = join(dir, name);
      if (isExecutableFile(full)) return full;
    }
  }
  const miseData = process.env.MISE_DATA_DIR || join(homedir(), ".local/share/mise");
  const miseChrome = join(miseData, "installs/http-chrome-for-testing/latest/chrome-linux64/chrome");
  if (isExecutableFile(miseChrome)) return miseChrome;
  return "chrome";
}

function withTimeout(promise, ms, label) {
  let timer;
  return Promise.race([
    promise,
    new Promise((_, fail) => {
      timer = setTimeout(() => fail(new Error(`lab_report: ${label} timed out after ${ms}ms`)), ms);
    }),
  ]).finally(() => clearTimeout(timer));
}

// Newest run that scored every page in the live manifest; filtered (partial) runs only as a fallback.
async function newestLabRun() {
  const res = await fetch(`${BASE}/lab/manifest.json`, { signal: AbortSignal.timeout(15_000) });
  const text = await res.text();
  if (!res.ok || !text.trim()) throw new Error(`lab_report: ${BASE}/lab/manifest.json returned HTTP ${res.status} with ${text.length} bytes; is the lab being rebuilt?`);
  const manifest = JSON.parse(text);
  const live = new Set(manifest.cases.map((c) => c.path));
  if (!existsSync(STATE)) throw new Error(`lab_report: state directory ${STATE} does not exist; run \`mise run lab\` first`);
  const runs = readdirSync(STATE).filter((d) => RUN_DIR_RE.test(d)).sort().reverse();
  let partial = null;
  for (const d of runs) {
    const file = join(STATE, d, "summary.json");
    const lab = existsSync(file) ? JSON.parse(readFileSync(file, "utf8")).lab : null;
    if (!lab) continue;
    const scored = new Set(lab.cases.map((c) => c.path));
    if ([...live].every((p) => scored.has(p))) return join(STATE, d);
    partial ??= join(STATE, d);
  }
  if (partial) {
    console.error(`lab_report: no run covers all ${live.size} live lab pages; using partial run ${partial}`);
    return partial;
  }
  throw new Error(`lab_report: no run with a "lab" key under ${STATE}; run \`mise run lab\` first`);
}

const RUN = opts.run ? resolve(opts.run) : await newestLabRun();
const summary = JSON.parse(readFileSync(join(RUN, "summary.json"), "utf8"));
if (!summary.lab) throw new Error(`lab_report: ${RUN}/summary.json has no "lab" key`);
const reports = JSON.parse(readFileSync(join(RUN, "reports.json"), "utf8"));
const cases = summary.lab.cases;
const slug = (path) => path.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "home";

// ---------- headless Chrome over CDP ----------

async function launchChrome() {
  const chromeBin = resolveChromeBinary();
  const dir = mkdtempSync(join(tmpdir(), "xpv-lab-report-"));
  const proc = spawn(chromeBin, ["--headless=new", "--disable-gpu", "--no-sandbox", "--hide-scrollbars",
    "--remote-debugging-port=0", `--user-data-dir=${dir}`, "about:blank"], { stdio: "ignore" });
  const exited = new Promise((ok) => {
    proc.once("exit", ok);
    proc.once("error", ok);
  });
  const isAlive = () => proc.exitCode === null && proc.signalCode === null;
  const close = async () => {
    if (isAlive()) {
      proc.kill("SIGTERM");
      await Promise.race([exited, new Promise((r) => setTimeout(r, 3000))]);
      if (isAlive()) {
        proc.kill("SIGKILL");
        await Promise.race([exited, new Promise((r) => setTimeout(r, 2000))]);
      }
    }
    rmSync(dir, { recursive: true, force: true });
  };
  const portFile = join(dir, "DevToolsActivePort");
  try {
    await new Promise((ok, fail) => {
      const started = Date.now();
      proc.once("error", (err) => fail(new Error(`lab_report: failed to spawn ${chromeBin}: ${err.message}`)));
      const check = () => {
        try {
          if (existsSync(portFile) && readFileSync(portFile, "utf8").includes("\n")) return ok();
          if (!isAlive() || Date.now() - started > 20_000) return fail(new Error(`lab_report: chrome (${chromeBin}) did not open a DevTools port`));
          setTimeout(check, 50);
        } catch (err) {
          fail(err);
        }
      };
      check();
    });
    const port = readFileSync(portFile, "utf8").split("\n")[0];
    return { port, close };
  } catch (err) {
    await close();
    throw err;
  }
}

function connect(url) {
  const ws = new WebSocket(url);
  let id = 0;
  const pending = new Map();
  const listeners = new Set();
  const abortAll = (err) => {
    for (const { fail } of pending.values()) fail(err);
    pending.clear();
  };
  ws.addEventListener("close", () => abortAll(new Error("lab_report: CDP socket closed")));
  ws.addEventListener("error", () => abortAll(new Error("lab_report: CDP socket error")));
  ws.addEventListener("message", (m) => {
    const msg = JSON.parse(m.data);
    if (msg.id && pending.has(msg.id)) {
      const { ok, fail } = pending.get(msg.id);
      pending.delete(msg.id);
      if (msg.error) fail(new Error(`${msg.error.message} (${msg.error.code})`)); else ok(msg.result);
    } else for (const l of listeners) l(msg);
  });
  const call = (method, params = {}, timeoutMs = TAB_TIMEOUT_MS) =>
    withTimeout(
      new Promise((ok, fail) => {
        id += 1;
        pending.set(id, { ok, fail });
        ws.send(JSON.stringify({ id, method, params }));
      }),
      timeoutMs,
      `CDP ${method}`,
    );
  const once = (method, timeoutMs = TAB_TIMEOUT_MS) => {
    let handler;
    return withTimeout(
      new Promise((ok) => {
        handler = (msg) => {
          if (msg.method === method) {
            listeners.delete(handler);
            ok(msg.params);
          }
        };
        listeners.add(handler);
      }),
      timeoutMs,
      `CDP event ${method}`,
    ).finally(() => {
      if (handler) listeners.delete(handler);
    });
  };
  const opened = withTimeout(
    new Promise((ok, fail) => { ws.addEventListener("open", ok); ws.addEventListener("error", fail); }),
    TAB_TIMEOUT_MS,
    "CDP socket open",
  );
  return { opened, call, once, close: () => ws.close() };
}

// Resolves once the DOM has been quiet for QUIET_MS (capped at QUIET_CAP_MS), then fonts are ready.
const QUIET_JS = `new Promise((done) => {
  let timer; const start = performance.now();
  const finish = () => { obs.disconnect(); document.fonts.ready.then(() => requestAnimationFrame(() => requestAnimationFrame(() => done(true)))); };
  const arm = () => { clearTimeout(timer); if (performance.now() - start > ${QUIET_CAP_MS}) return finish(); timer = setTimeout(finish, ${QUIET_MS}); };
  const obs = new MutationObserver(arm);
  obs.observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
  arm();
})`;

const BOUNDS_JS = `(() => {
  const el = document.querySelector("figure[data-xpv-case]");
  const r = (el || document.documentElement).getBoundingClientRect();
  const w = el ? r.width : document.documentElement.scrollWidth;
  const h = el ? r.height : document.documentElement.scrollHeight;
  return { found: !!el, x: r.left + scrollX, y: r.top + scrollY, w, h };
})()`;

async function shoot(port, path) {
  const targetRes = await fetch(`http://127.0.0.1:${port}/json/new?about:blank`, {
    method: "PUT",
    signal: AbortSignal.timeout(15_000),
  });
  const target = await targetRes.json();
  const page = connect(target.webSocketDebuggerUrl);
  try {
    await page.opened;
    await page.call("Page.enable");
    await page.call("Emulation.setDeviceMetricsOverride", { width: 1280, height: 800, deviceScaleFactor: 2, mobile: false });
    const loaded = page.once("Page.loadEventFired");
    loaded.catch(() => {});
    const nav = await page.call("Page.navigate", { url: BASE + path });
    if (nav.errorText) throw new Error(`navigate ${path}: ${nav.errorText}`);
    await loaded;
    await page.call("Runtime.evaluate", { expression: QUIET_JS, awaitPromise: true });
    const b = (await page.call("Runtime.evaluate", { expression: BOUNDS_JS, returnByValue: true })).result.value;
    const x = Math.max(0, Math.floor(b.x - PAD));
    const y = Math.max(0, Math.floor(b.y - PAD));
    const clip = { x, y, width: Math.ceil(b.x + b.w + PAD) - x, height: Math.ceil(b.y + b.h + PAD) - y, scale: 1 };
    const shot = await page.call("Page.captureScreenshot", { format: "png", captureBeyondViewport: true, clip });
    mkdirSync(join(OUT, "img"), { recursive: true });
    writeFileSync(join(OUT, "img", `${slug(path)}@2x.png`), Buffer.from(shot.data, "base64"));
    return { found: b.found };
  } finally {
    page.close();
    await fetch(`http://127.0.0.1:${port}/json/close/${target.id}`, {
      signal: AbortSignal.timeout(5_000),
    }).catch(() => {});
  }
}

async function screenshotAll(paths) {
  if (!paths.length) return { failures: [], missingFigure: [] };
  const chrome = await launchChrome();
  const failures = [];
  const missingFigure = [];
  let next = 0;
  let done = 0;
  const worker = async () => {
    while (next < paths.length) {
      const path = paths[next++];
      try {
        const { found } = await shoot(chrome.port, path);
        if (!found) missingFigure.push(path);
      } catch (err) {
        failures.push(`${path}: ${err.message}`);
      }
      done += 1;
      if (done % 50 === 0 || done === paths.length) process.stderr.write(`lab_report: ${done}/${paths.length} screenshots\n`);
    }
  };
  try {
    await Promise.all(Array.from({ length: TABS }, worker));
  } finally {
    await chrome.close();
  }
  return { failures, missingFigure };
}

// ---------- data model ----------

function pngSize(file) {
  const buf = readFileSync(file);
  return { w: buf.readUInt32BE(16), h: buf.readUInt32BE(20) };
}

const MARK_KIND = { bar: "bar", line: "line", area: "line", point: "scatter", box: "box", cell: "heatmap" };
function inferKind(c) {
  if (c.kind) return c.kind;
  const marks = {};
  for (const f of reports[c.path]?.dom_metrics?.figures ?? []) {
    for (const [k, n] of Object.entries(f.facts?.marks ?? {})) marks[k] = (marks[k] ?? 0) + n;
  }
  const top = Object.entries(marks).filter(([k]) => MARK_KIND[k]).sort((a, b) => b[1] - a[1])[0];
  return top ? MARK_KIND[top[0]] : null;
}

const byPath = new Map(cases.map((c) => [c.path, c]));
const backends = [...BACKENDS.filter((b) => cases.some((c) => c.backend === b)), ...new Set(cases.map((c) => c.backend).filter((b) => !BACKENDS.includes(b)))];
const findings = [...new Set(cases.filter((c) => c.finding).map((c) => c.finding))];
const cleanKinds = [...new Set(cases.filter((c) => !c.finding).map((c) => c.kind))].sort();
const rowId = (row) => (row.startsWith("(clean ") ? `clean-${row.slice(7, -1)}` : row);

// cell[row][backend] = { bad, twin }  (clean rows hold the shared clean page in `twin`)
const cell = new Map();
for (const c of cases) {
  const r = rowId(c.row);
  if (!cell.has(r)) cell.set(r, new Map());
  const slot = cell.get(r).get(c.backend) ?? {};
  if (c.variant === "bad") slot.bad = c; else slot.twin = c;
  cell.get(r).set(c.backend, slot);
}
const rows = [...findings, ...cleanKinds.map((k) => `clean-${k}`)];

const bad = cases.filter((c) => c.variant === "bad");
const clean = cases.filter((c) => c.variant === "clean");
const count = (list, outcome) => list.filter((c) => c.outcome === outcome).length;
const pct = (n, d) => (d ? `${Math.round((100 * n) / d)}%` : "n/a");

// ---------- HTML ----------

const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (ch) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[ch]);
const OUTCOME_LABEL = { hit: "hit", miss: "miss", clean: "quiet", "false-alarm": "false alarm", error: "error" };
const badge = (o, extra = "") => `<span class="b b-${esc(o)}${extra}">${esc(OUTCOME_LABEL[o] ?? o)}</span>`;

const CSS = `
:root { --hit:#15803d; --miss:#dc2626; --clean:#64748b; --fa:#ea580c; --err:#111827; --line:#e5e7eb; --muted:#6b7280; }
* { box-sizing: border-box; }
body { margin: 0; font: 15px/1.5 system-ui, -apple-system, "Segoe UI", sans-serif; color: #111827; background: #f8fafc; }
main { max-width: 1600px; margin: 0 auto; padding: 24px 32px 64px; }
h1 { font-size: 26px; margin: 0 0 4px; } h2 { font-size: 20px; margin: 32px 0 8px; } h3 { font-size: 16px; margin: 0; }
a { color: #1d4ed8; text-decoration: none; } a:hover { text-decoration: underline; }
.meta { color: var(--muted); font-size: 13px; }
.kpis { display: flex; gap: 16px; flex-wrap: wrap; margin: 20px 0; }
.kpi { background: #fff; border: 1px solid var(--line); border-radius: 10px; padding: 14px 20px; min-width: 180px; }
.kpi .v { font-size: 28px; font-weight: 650; } .kpi .l { color: var(--muted); font-size: 13px; }
.b { display: inline-block; min-width: 54px; padding: 1px 8px; border-radius: 999px; font-size: 12px; font-weight: 600; text-align: center; color: #fff; white-space: nowrap; }
.b-hit { background: var(--hit); } .b-miss { background: var(--miss); } .b-clean { background: #e2e8f0; color: #334155; }
.b-false-alarm { background: var(--fa); } .b-error { background: var(--err); }
.b.small { min-width: 0; padding: 0 6px; font-size: 10px; margin-left: 4px; }
.controls { display: flex; gap: 20px; align-items: center; margin: 8px 0 12px; flex-wrap: wrap; font-size: 14px; }
.wrap { overflow: auto; max-height: 80vh; border: 1px solid var(--line); border-radius: 10px; background: #fff; }
table.m { border-collapse: separate; border-spacing: 0; font-size: 13px; }
table.m th, table.m td { padding: 4px 8px; border-bottom: 1px solid var(--line); white-space: nowrap; }
table.m thead th { position: sticky; top: 0; background: #f1f5f9; z-index: 2; text-align: center; }
table.m th.rh { position: sticky; left: 0; background: #fff; z-index: 1; text-align: left; font-weight: 500; }
table.m thead th.rh { z-index: 3; background: #f1f5f9; }
table.m tfoot td, table.m tfoot th { position: sticky; bottom: 0; background: #f1f5f9; font-weight: 600; text-align: center; }
table.m tfoot th.rh { z-index: 3; }
table.m td { text-align: center; } table.m td a:hover { text-decoration: none; filter: brightness(1.1); }
tr.cleanrow th.rh { color: var(--muted); font-style: italic; }
.legend { display: flex; gap: 12px; flex-wrap: wrap; font-size: 13px; color: var(--muted); margin-top: 8px; }
section.be { background: #fff; border: 1px solid var(--line); border-radius: 10px; padding: 16px 20px; margin: 16px 0; }
section.be header { display: flex; gap: 12px; align-items: baseline; flex-wrap: wrap; margin-bottom: 12px; }
.pair { display: grid; grid-template-columns: repeat(auto-fit, minmax(420px, 1fr)); gap: 20px; }
.pane h4 { margin: 0 0 6px; font-size: 14px; display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
.pane img { max-width: 100%; height: auto; border: 1px solid var(--line); border-radius: 6px; background: #fff; display: block; }
.ids { font-size: 12px; color: var(--muted); margin: 6px 0; } .ids code { background: #f1f5f9; padding: 1px 5px; border-radius: 4px; color: #111827; }
.ids code.noise { color: var(--fa); } .ids code.expected { background: #dcfce7; }
table.d { border-collapse: collapse; width: 100%; font-size: 12.5px; margin-top: 8px; }
table.d th, table.d td { border-top: 1px solid var(--line); padding: 4px 6px; text-align: left; vertical-align: top; }
table.d th { color: var(--muted); font-weight: 600; }
.tier-wrong { color: var(--miss); font-weight: 600; } .tier-bad { color: var(--fa); font-weight: 600; } .tier-ugly { color: var(--muted); }
nav.top { font-size: 14px; margin-bottom: 12px; }
`;

const page = (title, body, script = "") => `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="robots" content="noindex"><title>${esc(title)}</title><style>${CSS}</style></head>
<body><main>${body}</main>${script ? `<script>${script}</script>` : ""}</body></html>
`;

function imageTag(path, prefix) {
  const file = `${slug(path)}@2x.png`;
  const abs = join(OUT, "img", file);
  if (!existsSync(abs)) return `<p class="meta">No screenshot.</p>`;
  const { w, h } = pngSize(abs);
  const src = `${prefix}img/${file}`;
  return `<a href="${src}" target="_blank" rel="noopener"><img src="${src}" srcset="${src} 2x" width="${Math.round(w / 2)}" height="${Math.round(h / 2)}" loading="lazy" alt="${esc(path)}"></a>`;
}

function defectTable(path) {
  const defects = reports[path]?.defects ?? [];
  if (!defects.length) return `<p class="ids">No defects reported.</p>`;
  const tr = defects.map((d) => `<tr><td><code>${esc(d.rule_id)}</code></td><td class="tier-${esc(d.tier)}">${esc(d.tier)}</td><td>${esc(d.measured)}</td><td>${esc(d.fix)}</td><td>${esc(d.citation)}</td></tr>`).join("");
  return `<table class="d"><thead><tr><th>rule</th><th>tier</th><th>measured</th><th>fix</th><th>citation</th></tr></thead><tbody>${tr}</tbody></table>`;
}

function pane(label, c, expected) {
  if (!c) return "";
  const noise = new Set(c.noise ?? []);
  const ids = c.emitted.length
    ? c.emitted.map((id) => `<code class="${id === expected ? "expected" : noise.has(id) ? "noise" : ""}">${esc(id)}</code>`).join(" ")
    : "none";
  const liveHref = BASE + c.path;
  return `<div class="pane"><h4>${esc(label)} ${badge(c.outcome)} <a class="meta" href="${esc(liveHref)}" target="_blank" rel="noopener">live page</a></h4>
${imageTag(c.path, "../")}
<div class="ids">emitted: ${ids}</div>${defectTable(c.path)}</div>`;
}

function findingPage(row) {
  const isClean = row.startsWith("clean-");
  const title = isClean ? `(clean ${row.slice(6)})` : row;
  const sections = [];
  for (const be of backends) {
    const slot = cell.get(row)?.get(be);
    if (!slot) continue;
    let twin = slot.twin;
    let twinLabel = isClean ? "clean page" : "clean twin";
    if (!twin && slot.bad) {
      const kind = inferKind(slot.bad);
      const shared = kind && byPath.get(`/lab/${be}/clean-${kind}/`);
      if (shared) { twin = shared; twinLabel = `shared clean-${kind}`; }
    }
    sections.push(`<section class="be" id="${esc(be)}"><header><h3>${esc(be)}</h3>${slot.bad ? badge(slot.bad.outcome) : ""}${slot.twin ? badge(slot.twin.outcome, " small") : ""}</header>
<div class="pair">${pane("seeded defect", slot.bad, row)}${pane(twinLabel, twin, row)}</div></section>`);
  }
  return page(`xpv lab: ${title}`, `<nav class="top"><a href="../index.html">All findings</a></nav>
<h1>${esc(title)}</h1><p class="meta">${isClean ? "Shared clean page: every backend must stay quiet." : "Left: page seeded with this defect (xpv must emit it). Right: the clean twin, or the backend's shared clean page of the same kind (xpv must stay quiet)."} Green rule ids are the expected finding, orange ones are noise.</p>
${sections.join("\n")}`);
}

function indexPage() {
  const badHit = count(bad, "hit");
  const cleanQuiet = count(clean, "clean");
  const errors = count(cases, "error");
  const fa = count(clean, "false-alarm");
  const head = backends.map((b) => `<th data-be="${esc(b)}">${esc(b)}</th>`).join("");
  const body = rows.map((row) => {
    const isClean = row.startsWith("clean-");
    const rowOutcomes = [];
    const tds = backends.map((be) => {
      const slot = cell.get(row)?.get(be);
      if (!slot) return `<td data-be="${esc(be)}"></td>`;
      const parts = [];
      const cellOutcomes = [];
      if (slot.bad) { parts.push(badge(slot.bad.outcome)); cellOutcomes.push(slot.bad.outcome); }
      if (slot.twin) { parts.push(slot.bad ? badge(slot.twin.outcome, " small") : badge(slot.twin.outcome)); cellOutcomes.push(slot.twin.outcome); }
      rowOutcomes.push(...cellOutcomes);
      return `<td data-be="${esc(be)}" data-o="${cellOutcomes.join(" ")}"><a href="finding/${esc(row)}.html#${esc(be)}" title="${esc(be)}">${parts.join("")}</a></td>`;
    }).join("");
    const label = isClean ? `(clean ${row.slice(6)})` : row;
    return `<tr class="${isClean ? "cleanrow" : ""}" data-o="${[...new Set(rowOutcomes)].join(" ")}"><th class="rh"><a href="finding/${esc(row)}.html">${esc(label)}</a></th>${tds}</tr>`;
  }).join("\n");
  const foot = backends.map((be) => {
    const b = bad.filter((c) => c.backend === be);
    const q = clean.filter((c) => c.backend === be);
    return `<td data-be="${esc(be)}" title="clean quiet ${count(q, "clean")}/${q.length}">${count(b, "hit")}/${b.length}<br><span class="meta">${pct(count(b, "hit"), b.length)}</span></td>`;
  }).join("");
  const docsPageCount = summary.docs?.pages ?? "the";
  const docs = summary.docs ? `<p class="meta">This run also scored ${docsPageCount} docs pages; see summary.json.</p>` : "";
  const script = `
const rowsEl = [...document.querySelectorAll("table.m tbody tr")];
const misses = document.getElementById("f-miss"), fas = document.getElementById("f-fa"), be = document.getElementById("f-be");
function apply() {
  const want = [misses.checked && "miss", fas.checked && "false-alarm"].filter(Boolean);
  for (const tr of rowsEl) {
    const cells = [...tr.querySelectorAll("td")].filter((td) => !be.value || td.dataset.be === be.value);
    const outs = cells.flatMap((td) => (td.dataset.o || "").split(" "));
    tr.hidden = want.length > 0 && !want.some((w) => outs.includes(w));
  }
  for (const el of document.querySelectorAll("[data-be]")) el.hidden = !!be.value && el.dataset.be !== be.value;
}
for (const el of [misses, fas, be]) el.addEventListener("change", apply);
apply();`;
  return page("xpv lab progress", `<h1>xpv lab progress</h1>
<p class="meta">Run <code>${esc(RUN)}</code> against <code>${esc(BASE)}</code>. ${cases.length} pages, ${findings.length} findings, ${backends.length} backends.</p>
<div class="kpis">
<div class="kpi"><div class="v">${badHit}/${bad.length}</div><div class="l">bad pages caught (${pct(badHit, bad.length)})</div></div>
<div class="kpi"><div class="v">${cleanQuiet}/${clean.length}</div><div class="l">clean pages quiet (${pct(cleanQuiet, clean.length)})</div></div>
<div class="kpi"><div class="v">${count(bad, "miss")}</div><div class="l">misses</div></div>
<div class="kpi"><div class="v">${fa}</div><div class="l">false alarms</div></div>
<div class="kpi"><div class="v">${errors}</div><div class="l">errors</div></div>
</div>${docs}
<div class="controls">
<label><input type="checkbox" id="f-miss"> misses only</label>
<label><input type="checkbox" id="f-fa"> false alarms only</label>
<label>backend <select id="f-be"><option value="">all</option>${backends.map((b) => `<option>${esc(b)}</option>`).join("")}</select></label>
</div>
<div class="wrap"><table class="m"><thead><tr><th class="rh">finding</th>${head}</tr></thead>
<tbody>${body}</tbody>
<tfoot><tr><th class="rh">recall (bad caught)</th>${foot}</tr></tfoot></table></div>
<div class="legend"><span>${badge("hit")} seeded defect caught</span><span>${badge("miss")} seeded defect missed</span><span>${badge("clean")} clean page quiet</span><span>${badge("false-alarm")} clean page flagged</span><span>${badge("error")} xpv error</span><span>small badge: clean twin</span></div>`, script);
}

// ---------- main ----------

const paths = cases.map((c) => c.path);
for (const sub of ["img", "finding"]) rmSync(join(OUT, sub), { recursive: true, force: true });
const { failures, missingFigure } = await screenshotAll(paths);
mkdirSync(join(OUT, "img"), { recursive: true });
mkdirSync(join(OUT, "finding"), { recursive: true });
writeFileSync(join(OUT, "index.html"), indexPage());
for (const row of rows) writeFileSync(join(OUT, "finding", `${row}.html`), findingPage(row));

const images = readdirSync(join(OUT, "img")).filter((f) => f.endsWith("@2x.png")).length;
console.log(`output: ${OUT}`);
console.log(`run: ${RUN}`);
console.log(`pages: ${rows.length + 1} (index + ${rows.length} finding pages)`);
console.log(`images: ${images} (${paths.length} cases)`);
if (missingFigure.length) console.log(`no figure[data-xpv-case], full page captured: ${missingFigure.join(", ")}`);
if (failures.length) {
  console.error(`lab_report: ${failures.length} screenshots failed:\n${failures.join("\n")}`);
  process.exit(1);
}
