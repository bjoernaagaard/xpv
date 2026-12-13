// Backend adapters: read one chart figure into backend-neutral facts for xpv's rules.
// Every adapter returns the same shape (see `ChartFacts` in src/report.rs). Fields an
// adapter cannot read stay at their empty default; rules then stay silent.

function xpvEmptyFacts() {
  return {
    title: null,
    panels: [],
    axes: [],
    marks: {},
    bars: [],
    points: { count: 0, min_opacity: 1, edge_touching: 0, size_mode: null, sizes_vary: false, size_exponent: null },
    overlaid_bar_groups: 0,
    lines: [],
    legend: null,
    frame: false,
    background: null,
    pattern: false,
    continuous_colors: [],
    continuous_ordered: false,
    animated: false,
    three_d: false,
    gauge: false,
    projection: null,
    error_bars: 0,
    group_sizes: [],
    texts: [],
    virtual_texts: [],
  };
}

function xpvPageRect(el) {
  const r = el.getBoundingClientRect();
  return { x: r.left + window.scrollX, y: r.top + window.scrollY, width: r.width, height: r.height };
}

function xpvCenter(rect) {
  return { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 };
}

function xpvInside(rect, outer, pad = 1) {
  const c = xpvCenter(rect);
  return c.x >= outer.x - pad && c.x <= outer.x + outer.width + pad && c.y >= outer.y - pad && c.y <= outer.y + outer.height + pad;
}

function xpvNum(text) {
  if (text === null || text === undefined) return NaN;
  const t = String(text).replace(/[−–]/g, "-").replace(/[,\s]/g, "").replace(/[^0-9eE.+-]/g, "");
  return t ? parseFloat(t) : NaN;
}

// Stroke colour as drawn on white, after stroke and group opacity.
function xpvEffectiveStroke(el) {
  const cs = getComputedStyle(el);
  const m = (cs.stroke || "").match(/rgba?\(([^)]+)\)/);
  if (!m) return cs.stroke || null;
  const [r, g, b, a = 1] = m[1].split(/[ ,/]+/).map(parseFloat);
  let alpha = a * (parseFloat(cs.strokeOpacity) || 1);
  for (let cur = el; cur && cur.nodeType === 1 && cur.tagName.toLowerCase() !== "svg"; cur = cur.parentElement) {
    const st = getComputedStyle(cur);
    alpha *= parseFloat(st.opacity) || 1;
    if (cur !== el) alpha *= parseFloat(cur.getAttribute("stroke-opacity") || "1");
  }
  const mix = (c) => Math.round(c * alpha + 255 * (1 - alpha));
  return `rgb(${mix(r)}, ${mix(g)}, ${mix(b)})`;
}

function xpvMark(facts, kind, n = 1) {
  facts.marks[kind] = (facts.marks[kind] || 0) + n;
}

// Parses an SVG path made of M/L/H/V/Z commands into points; returns null when it has curves.
function xpvPolyline(d) {
  if (!d) return null;
  const tokens = d.match(/[a-zA-Z]|-?\d*\.?\d+(?:e-?\d+)?/g) || [];
  const pts = [];
  let cmd = null;
  let x = 0;
  let y = 0;
  let i = 0;
  while (i < tokens.length) {
    const t = tokens[i];
    if (/[a-zA-Z]/.test(t)) {
      cmd = t;
      i += 1;
      if (cmd === "Z" || cmd === "z") continue;
      if (!/[MLHVmlhv]/.test(cmd)) return null;
      continue;
    }
    const n = parseFloat(t);
    if (cmd === "M" || cmd === "L") { x = n; y = parseFloat(tokens[i + 1]); i += 2; }
    else if (cmd === "m" || cmd === "l") { x += n; y += parseFloat(tokens[i + 1]); i += 2; }
    else if (cmd === "H") { x = n; i += 1; }
    else if (cmd === "h") { x += n; i += 1; }
    else if (cmd === "V") { y = n; i += 1; }
    else if (cmd === "v") { y += n; i += 1; }
    else return null;
    pts.push([x, y]);
  }
  return pts;
}

// Whether numeric tick labels sit on a linear or a log scale, from their pixel positions.
function xpvTickScale(labels, dim) {
  const pts = labels.map((l) => [dim === "x" ? l.x : l.y, xpvNum(l.text)]).filter((p) => Number.isFinite(p[1]));
  if (pts.length < 3) return "linear";
  const r2 = (xs, ys) => {
    const n = xs.length;
    const mx = xs.reduce((a, b) => a + b, 0) / n;
    const my = ys.reduce((a, b) => a + b, 0) / n;
    let sxy = 0, sxx = 0, syy = 0;
    for (let i = 0; i < n; i++) { sxy += (xs[i] - mx) * (ys[i] - my); sxx += (xs[i] - mx) ** 2; syy += (ys[i] - my) ** 2; }
    return sxx > 0 && syy > 0 ? (sxy * sxy) / (sxx * syy) : 0;
  };
  const pos = pts.map((p) => p[0]);
  const linear = r2(pos, pts.map((p) => p[1]));
  if (pts.some((p) => p[1] <= 0)) return "linear";
  const log = r2(pos, pts.map((p) => Math.log(p[1])));
  return log > 0.999 && log - linear > 0.02 ? "log" : "linear";
}

function xpvIsCurved(d) {
  return /[CcSsQqTtAa]/.test(d || "");
}

// Generic SVG geometry shared by the SVG adapters.
function xpvSvgLine(el, facts) {
  const cs = getComputedStyle(el);
  const r = xpvPageRect(el);
  const d = el.getAttribute("d") || "";
  const pts = xpvPolyline(d);
  const ctm = el.getScreenCTM ? el.getScreenCTM() : null;
  let endY = r.y + r.height / 2;
  let slopes = [];
  if (pts && pts.length >= 2 && ctm) {
    const toPage = ([px, py]) => [ctm.a * px + ctm.c * py + ctm.e + window.scrollX, ctm.b * px + ctm.d * py + ctm.f + window.scrollY];
    const page = pts.map(toPage);
    endY = page[page.length - 1][1];
    for (let k = 1; k < page.length; k++) {
      const dx = page[k][0] - page[k - 1][0];
      const dy = page[k][1] - page[k - 1][1];
      if (Math.abs(dx) + Math.abs(dy) > 0.5) slopes.push(Math.abs((Math.atan2(dy, dx) * 180) / Math.PI));
    }
    slopes = slopes.map((a) => (a > 90 ? 180 - a : a));
  }
  const width = (parseFloat(cs.strokeWidth) || 1) * (ctm ? Math.hypot(ctm.a, ctm.b) : 1);
  const vertices = pts ? pts.length : (d.match(/[MLCSQTAmlcsqta]/g) || []).length;
  facts.lines.push({ color: cs.stroke, width, curved: xpvIsCurved(d), end_y: endY, slopes: slopes.slice(0, 400), points: vertices });
  xpvMark(facts, "line");
}

function xpvSvgBar(el, facts, panelIndex) {
  const cs = getComputedStyle(el);
  const r = xpvPageRect(el);
  facts.bars.push({ x: r.x, y: r.y, width: r.width, height: r.height, fill: cs.fill, opacity: parseFloat(cs.opacity) * parseFloat(cs.fillOpacity || 1), label: null, value: null, panel: panelIndex });
  if ((cs.fill || "").startsWith("url(")) facts.pattern = true;
  xpvMark(facts, "bar");
}

function xpvSvgPoint(el, facts) {
  const cs = getComputedStyle(el);
  const r = xpvPageRect(el);
  facts._pointRects = facts._pointRects || [];
  facts._pointRects.push(r);
  facts.points.count += 1;
  const op = parseFloat(cs.opacity) * parseFloat(cs.fillOpacity || 1);
  facts.points.min_opacity = Math.min(facts.points.min_opacity, Number.isFinite(op) ? op : 1);
  xpvMark(facts, "point");
}

function xpvVerticalRule(el) {
  const r = xpvPageRect(el);
  return r.width <= 3 && r.height >= 4 ? r : null;
}

// Error bars: vertical rules centred on a bar top or a point, crossing it.
function xpvCountErrorBars(facts, rules) {
  let n = 0;
  for (const rule of rules) {
    const cx = rule.x + rule.width / 2;
    const top = rule.y;
    const bottom = rule.y + rule.height;
    const onBar = facts.bars.some((b) => Math.abs(b.x + b.width / 2 - cx) < 2 && b.y > top + 1 && b.y < bottom - 1);
    const onPoint = (facts._pointRects || []).some((p) => Math.abs(p.x + p.width / 2 - cx) < 2 && p.y + p.height / 2 > top + 1 && p.y + p.height / 2 < bottom - 1);
    if (onBar || onPoint) n += 1;
  }
  facts.error_bars += n;
}

// Box plots: floating rects (not standing on the axis) with whisker rules above and below.
function xpvCountBoxes(facts, rules) {
  const plot = facts.panels[0];
  if (!plot) return;
  let boxes = 0;
  for (const b of facts.bars) {
    if (b.y + b.height >= plot.y + plot.height - 2) continue;
    const cx = b.x + b.width / 2;
    const centred = rules.filter((r) => Math.abs(r.x + r.width / 2 - cx) < 2);
    const above = centred.some((r) => r.y < b.y - 1);
    const below = centred.some((r) => r.y + r.height > b.y + b.height + 1);
    if (above && below) boxes += 1;
  }
  if (boxes) {
    xpvMark(facts, "box", boxes);
    facts.bars = facts.bars.filter((b) => b.y + b.height >= plot.y + plot.height - 2);
    facts.marks.bar = facts.bars.length;
  }
}

function xpvFinishPoints(facts) {
  const rects = facts._pointRects || [];
  delete facts._pointRects;
  if (!rects.length) return;
  const plot = facts.panels.find((p) => rects.some((r) => xpvInside(r, p, 2)));
  if (plot) {
    facts.points.edge_touching = rects.filter((r) => {
      const c = xpvCenter(r);
      return Math.abs(c.x - plot.x) < 1.5 || Math.abs(c.x - plot.x - plot.width) < 1.5 ||
        Math.abs(c.y - plot.y) < 1.5 || Math.abs(c.y - plot.y - plot.height) < 1.5;
    }).length;
  }
  const sizes = rects.map((r) => r.width);
  const lo = Math.min(...sizes);
  const hi = Math.max(...sizes);
  facts.points.sizes_vary = hi - lo > 2;
  // How marker radius grows with the y value: 0.5 keeps area true, 1 scales the diameter.
  const yAxis = facts.axes.find((a) => a.dim === "y" && a.label_positions && a.label_positions.filter((l) => Number.isFinite(xpvNum(l.text))).length >= 2);
  if (facts.points.sizes_vary && yAxis) {
    const ticks = yAxis.label_positions.map((l) => [l.y, xpvNum(l.text)]).filter((t) => Number.isFinite(t[1]));
    const [a, b] = [ticks[0], ticks[ticks.length - 1]];
    const toValue = (py) => a[1] + ((py - a[0]) * (b[1] - a[1])) / (b[0] - a[0] || 1);
    const pairs = rects.map((r) => [Math.log(r.width / 2), Math.log(toValue(r.y + r.height / 2))]).filter((p) => Number.isFinite(p[0]) && Number.isFinite(p[1]));
    if (pairs.length >= 5) {
      const mx = pairs.reduce((s, p) => s + p[1], 0) / pairs.length;
      const my = pairs.reduce((s, p) => s + p[0], 0) / pairs.length;
      const sxy = pairs.reduce((s, p) => s + (p[1] - mx) * (p[0] - my), 0);
      const sxx = pairs.reduce((s, p) => s + (p[1] - mx) ** 2, 0);
      if (sxx > 0) facts.points.size_exponent = sxy / sxx;
    }
  }
}

// Labels bars with the category tick label nearest their centre on the band axis.
function xpvLabelBars(facts) {
  for (const axis of facts.axes) {
    if (!axis.label_positions || !axis.label_positions.length || axis.scale !== "band") continue;
    for (const b of facts.bars) {
      if (b.label) continue;
      if (axis.panel !== undefined && b.panel !== undefined && axis.panel !== b.panel) continue;
      const c = xpvCenter(b);
      let best = null;
      let bestD = Infinity;
      for (const lp of axis.label_positions) {
        const d = axis.dim === "x" ? Math.abs(lp.x - c.x) : Math.abs(lp.y - c.y);
        if (d < bestD) { bestD = d; best = lp; }
      }
      const tol = axis.dim === "x" ? Math.max(4, b.width / 2 + 2) : Math.max(4, b.height / 2 + 2);
      if (best && bestD <= tol) b.label = best.text;
    }
  }
}

function xpvLegendFromItems(entries, rect) {
  return entries.length ? { entries, x: rect.x, y: rect.y, width: rect.width, height: rect.height } : null;
}

function xpvGradientStops(svg, fill) {
  const m = (fill || "").match(/url\(["']?#([^"')]+)/);
  if (!m) return [];
  const grad = svg.ownerDocument.getElementById(m[1]);
  if (!grad) return [];
  return Array.from(grad.querySelectorAll("stop")).map((s) => getComputedStyle(s).stopColor || s.getAttribute("stop-color"));
}

// ---------------------------------------------------------------- Vega (SVG)

function xpvVegaFacts(root) {
  const facts = xpvEmptyFacts();
  const svg = root.querySelector("svg");
  if (!svg) return facts;
  const titleText = root.querySelector("g.role-title-text text");
  facts.title = titleText ? titleText.textContent.trim() : null;
  const backgrounds = Array.from(svg.querySelectorAll("path.background"))
    .filter((p) => !p.closest("g.role-legend, g.role-title, g.role-axis"))
    .map((p) => ({ el: p, rect: xpvPageRect(p) }))
    .filter((b) => b.rect.width > 20 && b.rect.height > 20);
  const leaves = backgrounds.filter((b) => !backgrounds.some((o) => o !== b && o.el.parentElement !== b.el.parentElement && b.el.parentElement.contains(o.el)));
  facts.panels = leaves.map((b) => b.rect);
  for (const b of leaves) {
    const cs = getComputedStyle(b.el);
    if (cs.stroke && cs.stroke !== "none" && (parseFloat(cs.strokeWidth) || 0) > 0 && !/rgba\([^)]*,\s*0\)/.test(cs.stroke)) facts.frame = true;
    if (cs.fill && cs.fill !== "none" && !/rgba\([^)]*,\s*0\)/.test(cs.fill)) facts.background = cs.fill;
  }
  const panelOf = (rect, dim) => {
    const inside = facts.panels.findIndex((p) => xpvInside(rect, p, 2));
    if (inside >= 0 || !dim) return inside < 0 ? 0 : inside;
    let best = 0;
    let bestOverlap = -1;
    facts.panels.forEach((p, i) => {
      const overlap = dim === "x"
        ? Math.min(rect.x + rect.width, p.x + p.width) - Math.max(rect.x, p.x)
        : Math.min(rect.y + rect.height, p.y + p.height) - Math.max(rect.y, p.y);
      if (overlap > bestOverlap) { bestOverlap = overlap; best = i; }
    });
    return best;
  };
  for (const axis of svg.querySelectorAll("g.role-axis")) {
    const aria = axis.getAttribute("aria-label") || "";
    const m = aria.match(/^(X|Y)-axis(?: titled '(.*?)')? for an? (?:(linear|log|pow|sqrt|symlog|time|utc|band|point|ordinal|discrete|quantize|threshold) )?scale with (?:values from (.+?) to (.+)|(\d+) values?)/);
    const labels = Array.from(axis.querySelectorAll("g.role-axis-label text")).map((t) => ({ text: t.textContent.trim(), ...xpvCenter(xpvPageRect(t)) }));
    const titleEl = axis.querySelector("g.role-axis-title text");
    const rect = xpvPageRect(axis);
    const grid = Array.from(axis.querySelectorAll("g.role-axis-grid line, g.role-axis-grid path"));
    const gridColor = grid.length ? getComputedStyle(grid[0]).stroke : null;
    const dim = m ? m[1].toLowerCase() : (rect.width > rect.height ? "x" : "y");
    const panel = panelOf(rect, dim);
    const plot = facts.panels[panel];
    let side = dim === "x" ? "bottom" : "left";
    if (plot) {
      if (dim === "y" && rect.x >= plot.x + plot.width - 2) side = "right";
      if (dim === "x" && rect.y + rect.height <= plot.y + 2) side = "top";
    }
    const scale = m && m[3] ? m[3] : (m && m[6] !== undefined ? "band" : "unknown");
    facts.axes.push({
      dim, side, panel,
      scale: scale === "discrete" || scale === "ordinal" || scale === "point" ? "band" : scale,
      domain: m && m[4] !== undefined ? [xpvNum(m[4]), xpvNum(m[5])] : null,
      title: titleEl ? titleEl.textContent.trim() : (m && m[2]) || null,
      ticks: labels.length,
      labels: labels.map((l) => l.text),
      label_positions: labels,
      grid: grid.length > 0,
      grid_color: gridColor,
    });
  }
  const rules = [];
  for (const g of svg.querySelectorAll("g.role-mark")) {
    const role = (g.getAttribute("aria-roledescription") || "").replace(/ mark container$/, "");
    const cls = g.getAttribute("class") || "";
    const type = role || (cls.match(/mark-(\w+)/) || [])[1] || "";
    const items = Array.from(g.children).filter((c) => c.tagName !== "g" || c.querySelector("path, rect"));
    if (/^(line|trail)$/.test(type) || cls.includes("mark-line")) {
      for (const p of g.querySelectorAll("path")) xpvSvgLine(p, facts);
    } else if (cls.includes("mark-area")) {
      xpvMark(facts, "area", items.length);
    } else if (cls.includes("mark-arc")) {
      xpvMark(facts, "arc", items.length);
    } else if (cls.includes("mark-rect")) {
      const rects = Array.from(g.querySelectorAll(":scope > path, :scope > rect"));
      const sizes = rects.map((p) => xpvPageRect(p));
      const ticks = sizes.length && sizes.every((r) => r.height <= 3 || r.width <= 3);
      if (ticks) continue;
      if (rects.length > 40 && sizes.every((r) => r.width < 60)) {
        const fills = new Set(rects.map((p) => getComputedStyle(p).fill));
        if (fills.size > 8) {
          xpvMark(facts, "cell", rects.length);
          for (const f of fills) facts.continuous_colors.push(f);
          continue;
        }
      }
      for (const p of rects) xpvSvgBar(p, facts, panelOf(xpvPageRect(p)));
    } else if (cls.includes("mark-symbol")) {
      for (const p of g.querySelectorAll(":scope > path")) xpvSvgPoint(p, facts);
    } else if (cls.includes("mark-rule")) {
      for (const p of g.querySelectorAll(":scope > line, :scope > path")) {
        const r = xpvVerticalRule(p);
        if (r) rules.push(r);
      }
      xpvMark(facts, "rule", items.length);
    } else if (cls.includes("mark-text")) {
      xpvMark(facts, "text", items.length);
      if (g.querySelectorAll("text").length && facts.lines.length) facts.direct_labels = true;
    } else if (cls.includes("mark-shape")) {
      xpvMark(facts, "geo", items.length);
    }
  }
  const legend = svg.querySelector("g.role-legend");
  if (legend) {
    const aria = legend.getAttribute("aria-label") || "";
    const entries = Array.from(legend.querySelectorAll("g.role-legend-entry g.role-legend-label text, g.role-legend-label text"));
    const symbols = Array.from(legend.querySelectorAll("g.role-legend-symbol path"));
    const items = entries.map((t, i) => ({ text: t.textContent.trim(), color: symbols[i] ? (getComputedStyle(symbols[i]).stroke !== "none" ? getComputedStyle(symbols[i]).stroke : getComputedStyle(symbols[i]).fill) : null }));
    if (/^Gradient legend/.test(aria)) {
      const grad = legend.querySelector("g.role-legend-gradient path");
      if (grad) {
        const stops = xpvGradientStops(svg, getComputedStyle(grad).fill);
        if (stops.length) { facts.continuous_colors = stops; facts.continuous_ordered = true; }
      }
    } else {
      facts.legend = xpvLegendFromItems(items, xpvPageRect(legend));
    }
  }
  xpvCountBoxes(facts, rules);
  xpvCountErrorBars(facts, rules);
  xpvFinishPoints(facts);
  xpvLabelBars(facts);
  const view = xpvVegaView(root);
  const scales = view && view._runtime ? view._runtime.scales || {} : {};
  for (const op of Object.values(scales)) {
    const value = op && op.value;
    if (typeof value === "function" && typeof value.fitSize === "function" && value.type) facts.projection = value.type;
  }
  const spec = xpvVegaSpec(root);
  if (spec) {
    if (!facts.projection) facts.projection = xpvVegaSpecProjection(spec);
    xpvVegaDetectViolin(spec, view, facts);
  }
  return facts;
}

// Inline Vega-Lite spec attached to the embed host when rendered by ESM wrappers.
function xpvVegaSpec(root) {
  const host = root.hasAttribute && root.hasAttribute("data-vega-spec")
    ? root
    : root.closest && root.closest("[data-vega-spec]");
  if (!host) return null;
  try {
    return JSON.parse(host.getAttribute("data-vega-spec") || "");
  } catch (_) {
    return null;
  }
}

function xpvVegaSpecProjection(spec) {
  if (!spec || typeof spec !== "object") return null;
  if (spec.projection && typeof spec.projection.type === "string") return spec.projection.type;
  for (const key of ["layer", "hconcat", "vconcat", "concat"]) {
    if (Array.isArray(spec[key])) {
      for (const child of spec[key]) {
        const p = xpvVegaSpecProjection(child);
        if (p) return p;
      }
    }
  }
  return spec.spec ? xpvVegaSpecProjection(spec.spec) : null;
}

// Detects Vega-Lite mirrored density violins (transform_density + centered mark_area)
// and reads per-group observation counts from the dataset or Vega runtime.
function xpvVegaDetectViolin(spec, view, facts) {
  const inner = spec.spec || spec;
  const transforms = Array.isArray(inner.transform) ? inner.transform : (Array.isArray(spec.transform) ? spec.transform : []);
  const densityTx = transforms.find((t) => t && t.density);
  const mark = inner.mark;
  const markType = typeof mark === "string" ? mark : (mark && mark.type);
  const enc = inner.encoding || {};
  const centered = (enc.x && enc.x.stack === "center") || (enc.y && enc.y.stack === "center");
  if (!densityTx || markType !== "area" || !centered) return;
  const groupFields = Array.isArray(densityTx.groupby) ? densityTx.groupby : [];
  let rows = null;
  const dataSpec = inner.data || spec.data;
  if (dataSpec && Array.isArray(dataSpec.values)) {
    rows = dataSpec.values;
  } else if (dataSpec && dataSpec.name && spec.datasets && Array.isArray(spec.datasets[dataSpec.name])) {
    rows = spec.datasets[dataSpec.name];
  } else if (view && typeof view.data === "function") {
    try { rows = view.data("source_0"); } catch (_) { rows = null; }
  }
  if (!Array.isArray(rows) || !rows.length) return;
  const counts = new Map();
  for (const row of rows) {
    const key = groupFields.length ? groupFields.map((f) => String(row[f])).join("|") : "all";
    counts.set(key, (counts.get(key) || 0) + 1);
  }
  const sizes = Array.from(counts.values());
  if (sizes.length) {
    xpvMark(facts, "violin", sizes.length);
    facts.group_sizes = sizes;
  }
}

// The Vega View drawing into `root`, when the page hook captured it.
function xpvVegaView(root) {
  return (window.__xpvVegaViews || []).find((v) => {
    const c = typeof v.container === "function" ? v.container() : null;
    return c && (root === c || root.contains(c) || c.contains(root));
  });
}

// ---------------------------------------------------------------- Plotly

function xpvPlotlyFacts(gd) {
  const facts = xpvEmptyFacts();
  const L = gd._fullLayout || {};
  const data = gd._fullData || [];
  const titleText = L.title && L.title.text;
  facts.title = titleText && !/^Click to enter/.test(titleText) ? titleText : null;
  const drags = Array.from(gd.querySelectorAll(".draglayer .nsewdrag"));
  facts.panels = drags.map((d) => xpvPageRect(d));
  const annotations = (L.annotations || []).filter((a) => a.text);
  const axisKeys = Object.keys(L).filter((k) => /^[xy]axis\d*$/.test(k));
  const placeholder = (t) => !t || /^Click to enter/.test(t);
  axisKeys.forEach((key) => {
    const ax = L[key];
    if (!ax || ax.visible === false) return;
    const dim = key[0];
    const id = ax._id || dim;
    const labels = Array.from(gd.querySelectorAll(`.${id}tick text, g.${dim}axislayer-above .${id}tick text`))
      .map((t) => ({ text: t.textContent.trim(), ...xpvCenter(xpvPageRect(t)) }))
      .filter((l) => l.text);
    let title = ax.title && !placeholder(ax.title.text) ? ax.title.text : null;
    if (!title && dim === "y") {
      const ann = annotations.find((a) => a.xref === "paper" && a.yref === "paper" && a.y >= 1 && a.x <= 0.05);
      if (ann) title = ann.text;
    }
    const panel = Math.max(0, axisKeys.filter((k) => k[0] === dim && !L[k].overlaying).indexOf(key));
    facts.axes.push({
      dim, side: ax.side || (dim === "x" ? "bottom" : "left"), panel: ax.overlaying ? 0 : panel,
      scale: ax.type === "category" ? "band" : ax.type === "date" ? "time" : ax.type || "unknown",
      domain: Array.isArray(ax.range) && ax.range.map(Number).every(Number.isFinite) ? ax.range.map(Number) : null,
      title, ticks: labels.length, labels: labels.map((l) => l.text), label_positions: labels,
      grid: !!ax.showgrid, grid_color: ax.gridcolor || null, overlaying: ax.overlaying || null,
      matches: ax.matches || null,
    });
    if (ax.mirror && ax.showline) facts._mirror = (facts._mirror || 0) + 1;
  });
  if ((facts._mirror || 0) >= 2) facts.frame = true;
  delete facts._mirror;
  facts.background = L.plot_bgcolor || null;
  if (L.sliders && L.sliders.length || (gd._transitionData && gd._transitionData._frames && gd._transitionData._frames.length)) facts.animated = true;
  if (L.geo && L.geo.projection) facts.projection = L.geo.projection.type;
  if (L.showlegend) {
    const leg = gd.querySelector("g.legend");
    if (leg) {
      const items = Array.from(leg.querySelectorAll("g.traces")).map((t) => {
        const sym = t.querySelector(".legendlines path, .legendpoints path, .legendundefined path, path");
        const cs = sym ? getComputedStyle(sym) : null;
        return { text: (t.querySelector(".legendtext") || {}).textContent || "", color: cs ? (cs.stroke !== "none" ? cs.stroke : cs.fill) : null };
      });
      facts.legend = xpvLegendFromItems(items, xpvPageRect(leg.querySelector(".bg") || leg));
    }
  }
  for (const t of data) {
    if (t.visible === false) continue;
    const type = t.type;
    const mode = t.mode || "";
    if (type === "bar" || type === "histogram") {
      if ((t.marker && t.marker.pattern && t.marker.pattern.shape) || []) {
        const shape = t.marker && t.marker.pattern && t.marker.pattern.shape;
        if (shape && (Array.isArray(shape) ? shape.some(Boolean) : shape)) facts.pattern = true;
      }
      if (t.error_y && t.error_y.visible) facts.error_bars += (t.y || []).length;
    } else if (type === "scatter" || type === "scattergl") {
      if (mode.includes("lines")) {
        if (t.line && t.line.shape === "spline") facts._spline = true;
        if (t.fill && t.fill !== "none") xpvMark(facts, "area");
      }
      if (mode.includes("markers")) {
        const m = t.marker || {};
        const op = Array.isArray(m.opacity) ? Math.min(...m.opacity) : (m.opacity ?? 1) * (t.opacity ?? 1);
        facts.points.min_opacity = Math.min(facts.points.min_opacity, op);
        if (Array.isArray(m.size)) {
          facts.points.sizes_vary = true;
          facts.points.size_mode = m.sizemode || "diameter";
        }
        if (t.error_y && t.error_y.visible) facts.error_bars += (t.y || []).length;
      }
      if (mode.includes("text") && mode.includes("markers")) xpvMark(facts, "text", (t.text || []).length);
    } else if (type === "pie") {
      xpvMark(facts, "arc", (t.values || []).length);
    } else if (type === "heatmap" || type === "contour") {
      xpvMark(facts, "cell", (t.z || []).flat().length);
      const cs = t.colorscale || [];
      facts.continuous_colors = cs.map((s) => s[1]);
      facts.continuous_ordered = true;
    } else if (type === "box") {
      xpvMark(facts, "box", 1);
      facts.group_sizes.push((t.y || t.x || []).length);
    } else if (type === "violin") {
      xpvMark(facts, "violin", 1);
      facts.group_sizes.push((t.y || t.x || []).length);
    } else if (type === "indicator") {
      if ((t.mode || "").includes("gauge")) facts.gauge = true;
    } else if (/3d$|^surface$|^mesh3d$|^cone$|^volume$/.test(type)) {
      facts.three_d = true;
    } else if (type === "choropleth" || type === "scattergeo") {
      xpvMark(facts, "geo", (t.locations || []).length);
    }
  }
  for (const p of gd.querySelectorAll(".barlayer .point path")) xpvSvgBar(p, facts, 0);
  for (const p of gd.querySelectorAll(".scatterlayer .trace .js-line")) {
    xpvSvgLine(p, facts);
    if (facts._spline) facts.lines[facts.lines.length - 1].curved = true;
  }
  delete facts._spline;
  for (const p of gd.querySelectorAll(".scatterlayer .points path.point")) xpvSvgPoint(p, facts);
  facts.panels.forEach((p, i) => facts.bars.forEach((b) => { if (xpvInside(b, p, 2)) b.panel = i; }));
  data.filter((t) => t.type === "bar").forEach((t) => {
    const xs = t.orientation === "h" ? t.y : t.x;
    const ys = t.orientation === "h" ? t.x : t.y;
    (xs || []).forEach((x, i) => {
      const bar = facts.bars.find((b) => b.label === null && b.value === null);
      if (bar) { bar.label = String(x); bar.value = Number(ys[i]); }
    });
  });
  const dataNotes = annotations.filter((a) => a.xref !== "paper" && !/ domain$/.test(a.xref || ""));
  if (dataNotes.length && facts.lines.length) facts.direct_labels = true;
  xpvFinishPoints(facts);
  return facts;
}

// ---------------------------------------------------------------- ECharts (canvas)

function xpvEchartsFacts(root) {
  const facts = xpvEmptyFacts();
  const ec = window.echarts;
  const inst = ec && typeof ec.getInstanceByDom === "function" ? ec.getInstanceByDom(root) : null;
  if (!inst) {
    const canvas = root.querySelector("canvas");
    return canvas ? xpvCanvasFactsFromLog(root, canvas) : facts;
  }
  const o = inst.getOption();
  const box = xpvPageRect(root);
  const arr = (v) => (Array.isArray(v) ? v : v ? [v] : []);
  const title = arr(o.title)[0];
  facts.title = title && title.text ? title.text : null;
  const vt = (text, style, role, rotate = 0) => {
    if (!text) return;
    facts.texts.push(String(text));
    facts.virtual_texts.push({ text: String(text).slice(0, 80), font_size_px: (style && style.fontSize) || 12, color: (style && style.color) || "#333", rotation_deg: Math.abs(rotate || 0), role });
  };
  if (facts.title) vt(facts.title, title.textStyle, "title");
  try {
    const grid = inst.getModel().getComponent("grid");
    const rect = grid && grid.coordinateSystem && grid.coordinateSystem.getRect();
    if (rect) facts.panels = [{ x: box.x + rect.x, y: box.y + rect.y, width: rect.width, height: rect.height }];
  } catch (_) { /* no cartesian grid */ }
  const g = arr(o.grid)[0];
  if (g && g.show && (g.borderWidth ?? 1) > 0) facts.frame = true;
  ["xAxis", "yAxis"].forEach((key) => {
    arr(o[key]).forEach((ax, i) => {
      if (!ax || ax.show === false) return;
      const dim = key[0];
      let domain = null;
      try {
        const model = inst.getModel().getComponent(key, i);
        const ext = model && model.axis && model.axis.scale.getExtent();
        if (ext && ax.type !== "category") domain = ext;
      } catch (_) { /* extent unavailable */ }
      const labels = (ax.data || []).map((d) => (typeof d === "object" && d ? d.value : d)).map(String);
      const labelStyle = ax.axisLabel || {};
      labels.slice(0, 60).forEach((l) => vt(l, labelStyle, "tick", labelStyle.rotate));
      if (ax.name) vt(ax.name, ax.nameTextStyle, "axis-title");
      let tickCount = labels.length;
      if (ax.type === "category" && labelStyle.interval !== 0) tickCount = Math.min(tickCount, 12);
      if (ax.type !== "category") {
        try {
          tickCount = inst.getModel().getComponent(key, i).axis.scale.getTicks().length;
        } catch (_) { tickCount = 6; }
      }
      facts.axes.push({
        dim, side: ax.position || (dim === "x" ? "bottom" : i === 0 ? "left" : "right"), panel: 0,
        scale: ax.type === "category" ? "band" : ax.type === "log" ? "log" : ax.type === "time" ? "time" : "linear",
        domain, title: ax.name || null, ticks: tickCount, labels,
        grid: !!(ax.splitLine && ax.splitLine.show !== false && (ax.splitLine.show || ax.type !== "category")),
        grid_color: ax.splitLine && ax.splitLine.lineStyle ? ax.splitLine.lineStyle.color : null,
      });
    });
  });
  if (arr(o.timeline).length || (o.options && o.options.length)) facts.animated = true;
  const aria = arr(o.aria)[0];
  if (aria && aria.decal && aria.decal.show) facts.pattern = true;
  const vm = arr(o.visualMap)[0];
  if (vm && vm.inRange && vm.inRange.color) { facts.continuous_colors = vm.inRange.color; facts.continuous_ordered = true; }
  const palette = o.color || [];
  const legendOpt = arr(o.legend)[0];
  const seriesList = arr(o.series);
  seriesList.forEach((s, si) => {
    const color = (s.itemStyle && s.itemStyle.color) || (s.lineStyle && s.lineStyle.color) || palette[si % palette.length];
    if (s.name) facts.texts.push(s.name);
    if (s.type === "bar") {
      const xs = (arr(o.xAxis)[0] || {}).data || (arr(o.yAxis)[0] || {}).data || [];
      (s.data || []).forEach((d, i) => {
        const v = typeof d === "object" && d ? d.value : d;
        const fill = (typeof d === "object" && d && d.itemStyle && d.itemStyle.color) || color;
        facts.bars.push({ x: 0, y: 0, width: 0, height: 0, fill, opacity: 1, label: xs[i] !== undefined ? String(xs[i]) : null, value: Number(v), panel: 0 });
      });
      xpvMark(facts, "bar", (s.data || []).length);
      if (s.label && s.label.show) vt("value labels", s.label, "label");
    } else if (s.type === "line") {
      const raw = s.data || [];
      const values = raw.map((d) => (Array.isArray(d) ? d[1] : typeof d === "object" && d ? d.value : d));
      const xs = ((arr(o.xAxis)[0] || {}).data || []);
      let page = [];
      try {
        page = raw.map((d, k) => inst.convertToPixel({ seriesIndex: si }, Array.isArray(d) ? d : [xs[k] !== undefined ? xs[k] : k, values[k]]));
      } catch (_) { page = []; }
      const slopes = [];
      for (let k = 1; k < page.length; k++) {
        const dx = page[k][0] - page[k - 1][0];
        const dy = page[k][1] - page[k - 1][1];
        if (Math.abs(dx) + Math.abs(dy) > 0.5) { let a = Math.abs((Math.atan2(dy, dx) * 180) / Math.PI); if (a > 90) a = 180 - a; slopes.push(a); }
      }
      facts.lines.push({ color, width: (s.lineStyle && s.lineStyle.width) || 2, curved: !!s.smooth, end_y: page.length ? box.y + page[page.length - 1][1] : -Number(values[values.length - 1]), slopes, points: values.length });
      if (s.endLabel && s.endLabel.show) facts.direct_labels = true;
      xpvMark(facts, "line");
      if (s.areaStyle) xpvMark(facts, "area");
    } else if (s.type === "scatter") {
      const n = (s.data || []).length;
      try {
        const xm = inst.getModel().getComponent("xAxis", 0).axis.scale.getExtent();
        const ym = inst.getModel().getComponent("yAxis", 0).axis.scale.getExtent();
        facts.points.edge_touching += (s.data || []).filter((d) => {
          const v = Array.isArray(d) ? d : d.value;
          return v[0] === xm[0] || v[0] === xm[1] || v[1] === ym[0] || v[1] === ym[1];
        }).length;
      } catch (_) { /* no cartesian extent */ }
      facts.points.count += n;
      facts.points.min_opacity = Math.min(facts.points.min_opacity, (s.itemStyle && s.itemStyle.opacity) ?? 1);
      xpvMark(facts, "point", n);
      if (typeof s.symbolSize === "function") {
        const sizes = (s.data || []).map((d) => s.symbolSize(Array.isArray(d) ? d : d.value));
        facts.points.sizes_vary = Math.max(...sizes) - Math.min(...sizes) > 2;
        facts.points.size_mode = "diameter";
      }
      if (s.label && s.label.show) xpvMark(facts, "text", n);
    } else if (s.type === "pie") {
      xpvMark(facts, "arc", (s.data || []).length);
      (s.data || []).forEach((d) => facts.texts.push(d.name));
    } else if (s.type === "boxplot") {
      xpvMark(facts, "box", (s.data || []).length);
    } else if (s.type === "heatmap") {
      xpvMark(facts, "cell", (s.data || []).length);
    } else if (s.type === "gauge") {
      facts.gauge = true;
    }
  });
  const barSeries = seriesList.filter((s) => s.type === "bar");
  const binLabels = ((arr(o.xAxis)[0] || {}).data || []).every((l) => Number.isFinite(xpvNum(l)));
  if (barSeries.length >= 2 && binLabels && barSeries.some((s) => s.stack || s.barGap === "-100%")) facts.overlaid_bar_groups = barSeries.length;
  // ZRender keeps every drawn text with its box: use those instead of option guesses.
  try {
    const drawn = inst.getZr().storage.getDisplayList(true)
      .filter((el) => el.style && typeof el.style.text === "string" && el.style.text.trim() && !el.invisible);
    if (drawn.length) {
      facts._zr_texts = drawn.slice(0, 400).map((el) => {
        const local = el.getBoundingRect().clone();
        const m = el.getComputedTransform && el.getComputedTransform();
        if (m) local.applyTransform(m);
        const rotation = Math.abs(((el.rotation || (el.parent && el.parent.rotation) || 0) * 180) / Math.PI);
        const size = parseFloat(String(el.style.font || "").match(/(\d+(?:\.\d+)?)px/)?.[1] || el.style.fontSize || 12);
        return { text: el.style.text.slice(0, 80), font_size_px: size, color: el.style.fill || "#333",
          rotation_deg: rotation > 180 ? 360 - rotation : rotation, role: "canvas",
          x: box.x + local.x, y: box.y + local.y, width: local.width, height: local.height };
      });
    }
  } catch (_) { /* zrender internals unavailable */ }
  if (legendOpt && legendOpt.show !== false) {
    const names = legendOpt.data && legendOpt.data.length ? legendOpt.data.map((d) => (typeof d === "object" ? d.name : d)) : seriesList.map((s) => s.name).filter(Boolean);
    let rect = { x: box.x + box.width - 120, y: box.y, width: 120, height: 40 };
    try {
      const model = inst.getModel().getComponent("legend");
      const view = inst.getViewOfComponentModel(model);
      const r = view.group.getBoundingRect();
      rect = { x: box.x + view.group.x + r.x, y: box.y + view.group.y + r.y, width: r.width, height: r.height };
    } catch (_) { /* legend view unavailable */ }
    const colorOf = (n) => { const i = seriesList.findIndex((s) => s.name === n); return i < 0 ? null : palette[i % palette.length]; };
    facts.legend = xpvLegendFromItems(names.map((n) => ({ text: n, color: colorOf(n) })), rect);
    names.forEach((n) => vt(n, legendOpt.textStyle, "legend"));
  }
  if (facts._zr_texts) facts.virtual_texts = facts._zr_texts;
  delete facts._zr_texts;
  return facts;
}

// ---------------------------------------------------------------- Observable Plot

function xpvPlotFacts(root) {
  const facts = xpvEmptyFacts();
  const svg = root.tagName.toLowerCase() === "svg" ? root : root.querySelector("svg[class^='plot-']:not([class$='-ramp'])");
  if (!svg) return facts;
  const h2 = root.querySelector(":scope > h2");
  facts.title = h2 ? h2.textContent.trim() : null;
  const groups = (label) => Array.from(svg.querySelectorAll(`:scope > g[aria-label="${label}"]`));
  const gridLines = (dim) => groups(`${dim}-grid`).flatMap((g) => Array.from(g.querySelectorAll("line, path")));
  const yGrid = gridLines("y").map(xpvPageRect);
  const xGrid = gridLines("x").map(xpvPageRect);
  const yTicks = groups("y-axis tick").flatMap((g) => Array.from(g.querySelectorAll("path, line"))).map(xpvPageRect);
  const xTicks = groups("x-axis tick").flatMap((g) => Array.from(g.querySelectorAll("path, line"))).map(xpvPageRect);
  const sv = xpvPageRect(svg);
  const left = yGrid.length ? Math.min(...yGrid.map((r) => r.x)) : yTicks.length ? Math.max(...yTicks.map((r) => r.x + r.width)) : sv.x;
  const right = yGrid.length ? Math.max(...yGrid.map((r) => r.x + r.width)) : xTicks.length ? Math.max(...xTicks.map((r) => r.x)) : sv.x + sv.width;
  const top = xGrid.length ? Math.min(...xGrid.map((r) => r.y)) : yTicks.length ? Math.min(...yTicks.map((r) => r.y)) : sv.y;
  const bottom = xGrid.length ? Math.max(...xGrid.map((r) => r.y + r.height)) : xTicks.length ? Math.min(...xTicks.map((r) => r.y)) : sv.y + sv.height;
  facts.panels = [{ x: left, y: top, width: Math.max(0, right - left), height: Math.max(0, bottom - top) }];
  for (const dim of ["x", "y"]) {
    const labels = groups(`${dim}-axis tick label`).flatMap((g) => Array.from(g.querySelectorAll("text")))
      .map((t) => ({ text: t.textContent.trim(), ...xpvCenter(xpvPageRect(t)) }))
      .filter((l) => l.text);
    const titleG = groups(`${dim}-axis label`)[0];
    const title = titleG ? titleG.textContent.replace(/[↑↓→←]/g, "").trim() : null;
    if (!labels.length && !title) continue;
    const nums = labels.map((l) => xpvNum(l.text)).filter(Number.isFinite);
    let scale = nums.length === labels.length && nums.length >= 2 ? "linear" : "band";
    if (scale === "linear") scale = xpvTickScale(labels, dim);
    facts.axes.push({
      dim, side: dim === "x" ? "bottom" : "left", panel: 0, scale,
      domain: nums.length ? [Math.min(...nums), Math.max(...nums)] : null,
      domain_from_ticks: true,
      title: title || null, ticks: labels.length, labels: labels.map((l) => l.text), label_positions: labels,
      grid: (dim === "x" ? xGrid : yGrid).length > 0,
      grid_color: (dim === "x" ? gridLines("x") : gridLines("y")).map(xpvEffectiveStroke)[0] || null,
    });
  }
  if (svg.querySelector(':scope > [aria-label="frame"]')) facts.frame = true;
  const rules = [];
  for (const g of svg.querySelectorAll(":scope > g[aria-label]")) {
    const label = g.getAttribute("aria-label");
    if (label === "bar" || label === "rect") for (const r of g.querySelectorAll("rect")) xpvSvgBar(r, facts, 0);
    else if (label === "line") for (const p of g.querySelectorAll("path")) xpvSvgLine(p, facts);
    else if (label === "dot") for (const c of g.querySelectorAll("circle, path")) xpvSvgPoint(c, facts);
    else if (label === "area") xpvMark(facts, "area");
    else if (label === "cell") {
      const cells = Array.from(g.querySelectorAll("rect"));
      xpvMark(facts, "cell", cells.length);
      facts.continuous_colors = Array.from(new Set(cells.map((c) => getComputedStyle(c).fill)));
    } else if (label === "rule") {
      for (const l of g.querySelectorAll("line")) {
        const r = xpvVerticalRule(l);
        if (r) { rules.push(r); xpvMark(facts, "rule"); }
      }
    } else if (label === "text") {
      xpvMark(facts, "text");
      if (facts.lines.length) facts.direct_labels = true;
    }
  }
  const swatches = Array.from(root.querySelectorAll("[class$='-swatch']"));
  if (swatches.length) {
    const wrap = swatches[0].parentElement;
    const items = swatches.map((s) => {
      const sw = s.querySelector("svg rect, svg");
      return { text: s.textContent.trim(), color: sw ? (getComputedStyle(sw).fill || getComputedStyle(sw).color) : null };
    });
    facts.legend = xpvLegendFromItems(items, xpvPageRect(wrap));
  }
  xpvCountBoxes(facts, rules);
  xpvCountErrorBars(facts, rules);
  xpvFinishPoints(facts);
  xpvLabelBars(facts);
  return facts;
}

// ---------------------------------------------------------------- matplotlib (SVG)

function xpvMplText(g) {
  const c = Array.from(g.childNodes).find((n) => n.nodeType === 8);
  return c ? c.nodeValue.trim() : "";
}

function xpvMplFacts(svg) {
  const facts = xpvEmptyFacts();
  const axesGroups = Array.from(svg.querySelectorAll("g[id^='axes_']"));
  const rules = [];
  axesGroups.forEach((axes, panel) => {
    const bgPatch = axes.querySelector(":scope > g[id^='patch_'] path");
    let plot = bgPatch ? xpvPageRect(bgPatch) : xpvPageRect(axes);
    if (plot.width < 2 && facts.panels.length) plot = facts.panels[0];
    facts.panels.push(plot);
    if (bgPatch) {
      const fill = getComputedStyle(bgPatch).fill;
      if (fill && fill !== "none") facts.background = fill;
    }
    const spines = Array.from(axes.querySelectorAll(":scope > g[id^='patch_']")).slice(1);
    const near = (a, b) => Math.abs(a - b) < 2;
    let topSpine = false;
    let rightSpine = false;
    for (const s of spines) {
      const p = s.querySelector("path");
      if (!p) continue;
      const r = xpvPageRect(p);
      const cs = getComputedStyle(p);
      const pts = xpvPolyline(p.getAttribute("d"));
      const isLine = pts && pts.length === 2 && cs.fill === "none";
      if (isLine && r.height < 2 && near(r.y, plot.y)) topSpine = true;
      else if (isLine && r.width < 2 && near(r.x, plot.x + plot.width)) rightSpine = true;
      else if (!isLine && pts) xpvSvgBar(p, facts, panel);
      else if (!isLine && xpvIsCurved(p.getAttribute("d"))) xpvMark(facts, "arc");
      if (!isLine && (cs.fill || "").startsWith("url(")) facts.pattern = true;
    }
    if (topSpine && rightSpine) facts.frame = true;
    axes.querySelectorAll(":scope > g[id^='matplotlib.axis_']").forEach((axis, ai) => {
      const dim = axis.querySelector(":scope > g[id^='ytick_']") ? "y" : axis.querySelector(":scope > g[id^='xtick_']") ? "x" : ai === 0 ? "x" : "y";
      const tickGroups = Array.from(axis.querySelectorAll(`:scope > g[id^='${dim}tick_']`));
      const labels = tickGroups.map((t) => t.querySelector("g[id^='text_']")).filter(Boolean)
        .map((g) => ({ text: xpvMplText(g), ...xpvCenter(xpvPageRect(g)) })).filter((l) => l.text);
      const titleG = axis.querySelector(":scope > g[id^='text_']");
      let grid = false;
      let gridColor = null;
      for (const t of tickGroups) {
        for (const lg of t.querySelectorAll("g[id^='line2d_'] path")) {
          const r = xpvPageRect(lg);
          const long = dim === "x" ? r.height > plot.height * 0.6 : r.width > plot.width * 0.6;
          if (long) { grid = true; gridColor = getComputedStyle(lg).stroke; }
        }
      }
      const logTicks = labels.some((l) => /10\^/.test(l.text)) || xpvTickScale(labels, dim) === "log";
      const nums = labels.map((l) => xpvNum(l.text.replace(/\$|\\mathdefault|[{}]/g, ""))).filter(Number.isFinite);
      const numeric = nums.length === labels.length && nums.length >= 2;
      const axisRect = xpvPageRect(axis);
      facts.axes.push({
        dim, panel, side: dim === "y" && axisRect.x > plot.x + plot.width / 2 ? "right" : dim === "x" ? "bottom" : "left",
        scale: logTicks ? "log" : numeric ? "linear" : "band",
        domain: numeric ? [Math.min(...nums), Math.max(...nums)] : null, domain_from_ticks: true,
        title: titleG ? xpvMplText(titleG) || null : null,
        ticks: labels.length, labels: labels.map((l) => l.text), label_positions: labels, grid, grid_color: gridColor,
      });
    });
    for (const lg of axes.querySelectorAll(":scope > g[id^='line2d_']")) {
      const p = lg.querySelector("path");
      const uses = lg.querySelectorAll("use");
      if (uses.length && p && (xpvPolyline(p.getAttribute("d")) || []).length <= 1) {
        uses.forEach((u) => xpvSvgPoint(u, facts));
      } else if (p && (xpvPolyline(p.getAttribute("d")) || [0, 0]).length >= 2) {
        const r = xpvPageRect(p);
        if (r.width <= 3 && r.height >= 4) { rules.push(r); xpvMark(facts, "rule"); }
        else if (r.width > 3) xpvSvgLine(p, facts);
      }
    }
    for (const coll of axes.querySelectorAll(":scope > g[id^='PathCollection_']")) {
      coll.querySelectorAll("use, :scope > path, :scope > g > path").forEach((u) => xpvSvgPoint(u, facts));
    }
    for (const coll of axes.querySelectorAll(":scope > g[id^='LineCollection_']")) {
      coll.querySelectorAll("path").forEach((p) => { const r = xpvVerticalRule(p); if (r) rules.push(r); });
      xpvMark(facts, "rule");
    }
    for (const coll of axes.querySelectorAll(":scope > g[id^='PolyCollection_'], :scope > g[id^='FillBetweenPolyCollection_']")) {
      xpvMark(facts, axes.querySelectorAll(":scope > g[id^='PolyCollection_']").length > 1 ? "violin" : "area");
      void coll;
    }
    if (axes.querySelector(":scope > g[id^='Poly3DCollection_'], :scope > g[id^='pane']") || /3d/i.test(axes.id)) facts.three_d = true;
    if (axes.querySelector("image")) xpvMark(facts, "cell");
    const legend = axes.querySelector(":scope > g[id^='legend_']") || (panel === 0 ? svg.querySelector("g#figure_1 > g[id^='legend_']") : null);
    if (legend) {
      const texts = Array.from(legend.querySelectorAll("g[id^='text_']"));
      const items = texts.map((t) => {
        const prev = t.previousElementSibling;
        const path = prev ? prev.querySelector("path") : null;
        return { text: xpvMplText(t), color: path ? getComputedStyle(path).stroke : null };
      });
      facts.legend = xpvLegendFromItems(items, xpvPageRect(legend));
    }
    const titleG = Array.from(axes.querySelectorAll(":scope > g[id^='text_']")).map(xpvMplText).filter(Boolean);
    if (titleG.length && !facts.title) facts.title = titleG[0];
    if (titleG.length > 1 && facts.lines.length) facts.direct_labels = true;
  });
  const sup = Array.from(svg.querySelectorAll(":scope > g > g[id^='text_']")).map(xpvMplText).filter(Boolean);
  if (sup.length) facts.title = sup[0];
  if (axesGroups.length === 1 && facts.three_d === false && axesGroups[0].querySelectorAll("g[id^='pane']").length) facts.three_d = true;
  xpvCountBoxes(facts, rules);
  xpvCountErrorBars(facts, rules);
  xpvFinishPoints(facts);
  xpvLabelBars(facts);
  return facts;
}

// ---------------------------------------------------------------- Canvas2D + uPlot

function xpvIsTimeTick(text) {
  const s = String(text || "").trim();
  return /^\d{1,2}:\d{2}(?::\d{2})?$/.test(s) ||
    /^\d{1,2}\s*(?:am|pm)\b/i.test(s) ||
    /^\d{4}-\d{2}-\d{2}/.test(s) ||
    /^\d{1,2}\/\d{1,2}(?:\/\d{2,4})?$/.test(s) ||
    /\b(?:Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)\b/i.test(s);
}

const xpvColorCache = new Map();
let xpvColorCtx = null;
function xpvNormalizeCssColor(color) {
  if (!color || typeof color !== "string") return color;
  // Chrome already serialises sRGB colours as rgb()/rgba(); convert everything else
  // (oklch(), lab(), color(), hex with alpha, names from options) through a canvas pixel.
  if (/^rgba?\(/i.test(color.trim()) || /^(?:none|transparent|currentcolor)$/i.test(color.trim()) || color.startsWith("url(")) return color;
  if (xpvColorCache.has(color)) return xpvColorCache.get(color);
  try {
    if (!xpvColorCtx) {
      const c = document.createElement("canvas");
      c.width = 1;
      c.height = 1;
      xpvColorCtx = c.getContext("2d", { willReadFrequently: true });
    }
    xpvColorCtx.clearRect(0, 0, 1, 1);
    xpvColorCtx.fillStyle = color;
    xpvColorCtx.fillRect(0, 0, 1, 1);
    const [r, g, b, a] = xpvColorCtx.getImageData(0, 0, 1, 1).data;
    const out = a >= 254 ? `rgb(${r}, ${g}, ${b})` : `rgba(${r}, ${g}, ${b}, ${(a / 255).toFixed(3)})`;
    xpvColorCache.set(color, out);
    return out;
  } catch (_) {
    return color;
  }
}

function xpvIsStrictNum(text) {
  const s = String(text || "").trim();
  return /^[+-−]?\s*[$€£¥]?\s*\d{1,3}(?:[,\s]\d{3})*(?:\.\d+)?\s*%?$/.test(s) ||
    /^[+-−]?\d+(?:\.\d+)?(?:e[+-]?\d+)?$/i.test(s);
}

function xpvCanvasFactsFromLog(root, canvas, opts = {}) {
  const facts = xpvEmptyFacts();
  if (opts.title) facts.title = opts.title;
  if (opts.legend) facts.legend = opts.legend;
  const log = canvas && window.__xpvCanvasLogs ? window.__xpvCanvasLogs.get(canvas) : null;
  if (!canvas || !log) {
    if (opts.panelRect && opts.panelRect.width > 10 && opts.panelRect.height > 10) {
      facts.panels = [opts.panelRect];
    }
    return facts;
  }

  const cRect = xpvPageRect(canvas);
  const sx = canvas.width > 0 && cRect.width > 0 ? canvas.width / cRect.width : 1;
  const sy = canvas.height > 0 && cRect.height > 0 ? canvas.height / cRect.height : 1;
  const px = (x) => cRect.x + x / sx;
  const py = (y) => cRect.y + y / sy;
  const pw = (w) => w / sx;
  const ph = (h) => h / sy;
  const toRect = (r) => ({ x: px(r.x), y: py(r.y), width: pw(r.width), height: ph(r.height) });

  const texts = log.texts.map((t) => {
    const x = px(t.x);
    const y = py(t.y);
    const width = pw(t.width);
    const height = ph(t.height);
    return {
      text: t.text,
      x,
      y,
      width,
      height,
      cx: x + width / 2,
      cy: y + height / 2,
      font_size_px: Math.max(1, t.fontSize / sy),
      color: xpvNormalizeCssColor(t.color || "rgb(0, 0, 0)"),
      rotation_deg: t.rotationDeg || 0,
    };
  });
  for (const t of texts) {
    facts.texts.push(t.text);
    facts.virtual_texts.push({
      text: t.text,
      font_size_px: t.font_size_px,
      color: t.color,
      rotation_deg: t.rotation_deg,
      role: "canvas",
      x: t.x,
      y: t.y,
      width: t.width,
      height: t.height,
    });
  }

  const strokes = log.strokes.map((s) => {
    const subpaths = s.subpaths.map((sp) => sp.map((p) => [px(p[0]), py(p[1])]));
    const box = s.box ? toRect(s.box) : null;
    const isOrtho = subpaths.length > 0 && subpaths.every((sp) => {
      if (sp.length !== 2) return false;
      const dx = Math.abs(sp[1][0] - sp[0][0]);
      const dy = Math.abs(sp[1][1] - sp[0][1]);
      return dx <= 2 || dy <= 2;
    });
    return {
      color: xpvNormalizeCssColor(s.color),
      lineWidth: s.lineWidth / sx,
      dash: s.dash || [],
      alpha: s.alpha,
      curved: s.curved,
      totalPts: s.totalPts,
      arcs: s.arcs,
      subpaths,
      box,
      isOrtho,
    };
  });

  const fills = log.fills.map((f) => ({
    color: xpvNormalizeCssColor(f.color),
    alpha: f.alpha,
    isRect: f.isRect,
    rect: f.rect ? toRect(f.rect) : null,
    box: f.box ? toRect(f.box) : null,
    arcs: f.arcs,
    curved: f.curved,
    totalPts: f.totalPts,
  }));

  // 1. Determine the inner plot panel rect.
  let panel = opts.panelRect && opts.panelRect.width > 10 && opts.panelRect.height > 10 ? opts.panelRect : null;
  if (!panel) {
    const hSegs = [];
    const vSegs = [];
    for (const s of strokes) {
      if (!s.isOrtho) continue;
      for (const [p0, p1] of s.subpaths) {
        const dx = Math.abs(p1[0] - p0[0]);
        const dy = Math.abs(p1[1] - p0[1]);
        if (dy <= 2 && dx >= cRect.width * 0.35) {
          hSegs.push({ x1: Math.min(p0[0], p1[0]), x2: Math.max(p0[0], p1[0]), y: (p0[1] + p1[1]) / 2 });
        } else if (dx <= 2 && dy >= cRect.height * 0.35) {
          vSegs.push({ y1: Math.min(p0[1], p1[1]), y2: Math.max(p0[1], p1[1]), x: (p0[0] + p1[0]) / 2 });
        }
      }
    }
    const left = hSegs.length ? Math.min(...hSegs.map((s) => s.x1)) : vSegs.length ? Math.min(...vSegs.map((s) => s.x)) : null;
    const right = hSegs.length ? Math.max(...hSegs.map((s) => s.x2)) : vSegs.length ? Math.max(...vSegs.map((s) => s.x)) : null;
    const top = vSegs.length
      ? Math.min(...vSegs.map((s) => s.y1), ...(hSegs.length ? hSegs.map((s) => s.y) : []))
      : hSegs.length ? Math.min(...hSegs.map((s) => s.y)) : null;
    const bottom = vSegs.length
      ? Math.max(...vSegs.map((s) => s.y2), ...(hSegs.length ? hSegs.map((s) => s.y) : []))
      : hSegs.length ? Math.max(...hSegs.map((s) => s.y)) : null;
    if (left !== null && right !== null && top !== null && bottom !== null && right - left > 20 && bottom - top > 20) {
      panel = { x: left, y: top, width: right - left, height: bottom - top };
    }
  }
  if (!panel) {
    const dataBoxes = strokes.filter((s) => !s.isOrtho && s.totalPts >= 3 && s.box).map((s) => s.box);
    if (dataBoxes.length) {
      const x1 = Math.min(...dataBoxes.map((b) => b.x));
      const y1 = Math.min(...dataBoxes.map((b) => b.y));
      const x2 = Math.max(...dataBoxes.map((b) => b.x + b.width));
      const y2 = Math.max(...dataBoxes.map((b) => b.y + b.height));
      if (x2 - x1 > 20 && y2 - y1 > 20) panel = { x: x1, y: y1, width: x2 - x1, height: y2 - y1 };
    }
  }
  if (panel) facts.panels = [panel];

  // 2. Classify fills (background, bars, points, areas, pie arcs).
  for (const f of fills) {
    if (!f.box) continue;
    if (f.isRect && f.rect) {
      const coversCanvas = f.rect.width >= cRect.width * 0.85 && f.rect.height >= cRect.height * 0.85;
      const coversPanel = panel && f.rect.width >= panel.width * 0.85 && f.rect.height >= panel.height * 0.85;
      if (coversCanvas || coversPanel) {
        facts.background = f.color;
        continue;
      }
      if (panel && xpvInside(f.rect, panel, 4) && f.rect.width >= 2 && f.rect.height >= 2) {
        facts.bars.push({
          x: f.rect.x,
          y: f.rect.y,
          width: f.rect.width,
          height: f.rect.height,
          fill: f.color,
          opacity: f.alpha,
          label: null,
          value: null,
          panel: 0,
        });
        xpvMark(facts, "bar");
      }
    } else if (panel && f.arcs >= 1 && f.box.width <= 30 && f.box.height <= 30 && xpvInside(f.box, panel, 4)) {
      facts._pointRects = facts._pointRects || [];
      facts._pointRects.push(f.box);
      facts.points.count += 1;
      facts.points.min_opacity = Math.min(facts.points.min_opacity, f.alpha);
      xpvMark(facts, "point");
    } else if (!panel && f.arcs >= 1 && f.box.width > 40) {
      xpvMark(facts, "arc");
    } else if (panel && f.totalPts >= 4 && f.arcs === 0 && xpvInside(f.box, panel, 4)) {
      xpvMark(facts, "area");
    }
  }

  // 3. Classify strokes (gridlines, spines, rules, data lines, stroked points).
  let xGrid = false;
  let xGridColor = null;
  let yGrid = false;
  let yGridColor = null;
  let topBorder = false;
  let bottomBorder = false;
  let leftBorder = false;
  let rightBorder = false;
  const rules = [];

  for (const s of strokes) {
    if (!s.box) continue;
    if (s.isOrtho) {
      if (!panel) continue;
      const isSingle = s.subpaths.length === 1;
      for (const [p0, p1] of s.subpaths) {
        const dx = Math.abs(p1[0] - p0[0]);
        const dy = Math.abs(p1[1] - p0[1]);
        if (dy <= 2 && dx >= panel.width * 0.8) {
          const y = (p0[1] + p1[1]) / 2;
          if (y < panel.y - 4 || y > panel.y + panel.height + 4) continue;
          const onTop = Math.abs(y - panel.y) <= 2.5;
          const onBottom = Math.abs(y - (panel.y + panel.height)) <= 2.5;
          if (onTop && isSingle) topBorder = true;
          else if (onBottom && isSingle) bottomBorder = true;
          if (!onBottom) {
            if (!onTop || !isSingle) {
              yGrid = true;
              if (!yGridColor) yGridColor = s.color;
            }
          }
        } else if (dx <= 2 && dy >= panel.height * 0.8) {
          const x = (p0[0] + p1[0]) / 2;
          if (x < panel.x - 4 || x > panel.x + panel.width + 4) continue;
          const onLeft = Math.abs(x - panel.x) <= 2.5;
          const onRight = Math.abs(x - (panel.x + panel.width)) <= 2.5;
          if (onLeft && isSingle) leftBorder = true;
          else if (onRight && isSingle) rightBorder = true;
          if (!onLeft) {
            if (!onRight || !isSingle) {
              xGrid = true;
              if (!xGridColor) xGridColor = s.color;
            }
          }
        } else if (dx <= 2 && dy >= 4 && dy < panel.height * 0.8) {
          const r = { x: Math.min(p0[0], p1[0]), y: Math.min(p0[1], p1[1]), width: Math.max(1, dx), height: dy };
          if (xpvInside(r, panel, 2)) rules.push(r);
        }
      }
      continue;
    }

    if (panel && s.arcs >= 1 && s.box.width <= 30 && s.box.height <= 30 && xpvInside(s.box, panel, 4)) {
      facts._pointRects = facts._pointRects || [];
      facts._pointRects.push(s.box);
      facts.points.count += 1;
      facts.points.min_opacity = Math.min(facts.points.min_opacity, s.alpha);
      xpvMark(facts, "point");
      continue;
    }

    if (panel && s.totalPts >= 3 && xpvInside(s.box, panel, 6)) {
      const slopes = [];
      let endY = s.box.y + s.box.height / 2;
      for (const sp of s.subpaths) {
        for (let k = 1; k < sp.length; k++) {
          const dx = sp[k][0] - sp[k - 1][0];
          const dy = sp[k][1] - sp[k - 1][1];
          if (Math.abs(dx) + Math.abs(dy) > 0.5) {
            let a = Math.abs((Math.atan2(dy, dx) * 180) / Math.PI);
            if (a > 90) a = 180 - a;
            slopes.push(a);
          }
        }
        if (sp.length) endY = sp[sp.length - 1][1];
      }
      facts.lines.push({
        color: s.color,
        width: s.lineWidth || 1,
        curved: s.curved,
        end_y: endY,
        slopes: slopes.slice(0, 400),
        points: s.totalPts,
      });
      xpvMark(facts, "line");
    }
  }
  if (topBorder && bottomBorder && leftBorder && rightBorder) facts.frame = true;

  // 4. Classify canvas texts into legend, axes, and title relative to `panel`.
  if (panel) {
    const used = new Set();

    // Candidate legend swatches outside the plot area (for canvas-drawn legends like ECharts).
    const swatches = [];
    for (const s of strokes) {
      if (!s.box || xpvInside(s.box, panel, 1)) continue;
      if (s.box.width >= 6 && s.box.width <= 40 && s.box.height <= 24) {
        swatches.push({
          x: s.box.x,
          y: s.box.y,
          maxX: s.box.x + s.box.width,
          maxY: s.box.y + s.box.height,
          cy: s.box.y + s.box.height / 2,
          color: s.color,
        });
      }
    }
    for (const f of fills) {
      if (!f.box || xpvInside(f.box, panel, 1)) continue;
      if (f.box.width >= 5 && f.box.width <= 36 && f.box.height >= 4 && f.box.height <= 24) {
        swatches.push({
          x: f.box.x,
          y: f.box.y,
          maxX: f.box.x + f.box.width,
          maxY: f.box.y + f.box.height,
          cy: f.box.y + f.box.height / 2,
          color: f.color,
        });
      }
    }

    if (!facts.legend && swatches.length) {
      const legItems = [];
      const legBoxes = [];
      for (const t of texts) {
        if (xpvInside(t, panel, 1)) continue;
        let bestSw = null;
        let bestDist = Infinity;
        for (const sw of swatches) {
          const dy = Math.abs(sw.cy - t.cy);
          const gap = t.x - sw.maxX;
          if (dy <= 12 && gap >= -6 && gap <= 28 && gap < bestDist) {
            bestDist = gap;
            bestSw = sw;
          }
        }
        if (bestSw) {
          used.add(t);
          legItems.push({ text: t.text, color: bestSw.color });
          legBoxes.push({ x: bestSw.x, y: Math.min(bestSw.y, t.y), maxX: t.x + t.width, maxY: Math.max(bestSw.maxY, t.y + t.height) });
        }
      }
      if (legItems.length) {
        const lx1 = Math.min(...legBoxes.map((b) => b.x));
        const ly1 = Math.min(...legBoxes.map((b) => b.y));
        const lx2 = Math.max(...legBoxes.map((b) => b.maxX));
        const ly2 = Math.max(...legBoxes.map((b) => b.maxY));
        facts.legend = xpvLegendFromItems(legItems, { x: lx1, y: ly1, width: lx2 - lx1, height: ly2 - ly1 });
      }
    }

    const buildAxis = (dim, side, tickItems, titleText, grid, gridColor) => {
      const sorted = tickItems.slice().sort((a, b) => (dim === "x" ? a.cx - b.cx : a.cy - b.cy));
      const labels = sorted.map((t) => ({ text: t.text, x: t.cx, y: t.cy }));
      const timeCount = sorted.filter((t) => xpvIsTimeTick(t.text)).length;
      const nums = sorted
        .filter((t) => !xpvIsTimeTick(t.text) && xpvIsStrictNum(t.text))
        .map((t) => xpvNum(t.text))
        .filter(Number.isFinite);
      let scale = "band";
      if (sorted.length > 0 && timeCount * 2 >= sorted.length) {
        scale = "time";
      } else if (nums.length >= 2 && nums.length * 2 >= sorted.length) {
        scale = xpvTickScale(labels, dim);
      }
      return {
        dim,
        side,
        panel: 0,
        scale,
        domain: (scale === "linear" || scale === "log") && nums.length >= 2 ? [Math.min(...nums), Math.max(...nums)] : null,
        domain_from_ticks: true,
        title: titleText || null,
        ticks: sorted.length,
        labels: sorted.map((t) => t.text),
        label_positions: labels,
        grid,
        grid_color: gridColor,
      };
    };

    // Left Y-axis ticks & title.
    const leftZone = texts.filter((t) => !used.has(t) && t.x + t.width <= panel.x + 12 && t.cy >= panel.y - 12 && t.cy <= panel.y + panel.height + 12);
    const leftRotated = leftZone.filter((t) => t.rotation_deg >= 45);
    const leftTicks = leftZone.filter((t) => t.rotation_deg < 45);
    let leftTitle = leftRotated.length ? leftRotated.map((t) => t.text).join(" ") : null;
    leftZone.forEach((t) => used.add(t));
    // ECharts places yAxis.name horizontally right above the left Y-axis top.
    if (!leftTitle) {
      const topUnit = texts.find((t) =>
        !used.has(t) &&
        t.y + t.height <= panel.y + 8 &&
        t.y >= panel.y - 34 &&
        t.x <= panel.x + 30 &&
        t.x + t.width >= panel.x - 50 &&
        !xpvIsStrictNum(t.text) &&
        !xpvIsTimeTick(t.text)
      );
      if (topUnit) {
        leftTitle = topUnit.text;
        used.add(topUnit);
      }
    }
    if (leftTicks.length || leftTitle) {
      facts.axes.push(buildAxis("y", "left", leftTicks, leftTitle, yGrid, yGridColor));
    }

    // Right Y-axis ticks & title (dual-axis).
    const rightZone = texts.filter((t) => !used.has(t) && t.x >= panel.x + panel.width - 12 && t.cy >= panel.y - 12 && t.cy <= panel.y + panel.height + 12);
    const rightRotated = rightZone.filter((t) => t.rotation_deg >= 45);
    const rightTicks = rightZone.filter((t) => t.rotation_deg < 45);
    let rightTitle = rightRotated.length ? rightRotated.map((t) => t.text).join(" ") : null;
    if (rightTicks.length >= 2 || rightTitle) {
      rightZone.forEach((t) => used.add(t));
      facts.axes.push(buildAxis("y", "right", rightTicks, rightTitle, false, null));
    }

    // Bottom X-axis ticks & title (collapse multi-line tick labels sharing the same column).
    const bottomZone = texts.filter((t) => !used.has(t) && t.y >= panel.y + panel.height - 6 && t.cx >= panel.x - 28 && t.cx <= panel.x + panel.width + 28);
    if (bottomZone.length) {
      bottomZone.forEach((t) => used.add(t));
      const minY = Math.min(...bottomZone.map((t) => t.y));
      const topRow = bottomZone.filter((t) => t.y - minY <= 12);
      const belowRow = bottomZone.filter((t) => t.y - minY > 12);
      // Items aligned vertically under a topRow tick are line-2 of multi-line ticks (e.g. uPlot dates).
      const xTicks = topRow.map((t) => ({ ...t }));
      const titleCandidates = [];
      for (const b of belowRow) {
        const parent = xTicks.find((t) => Math.abs(t.cx - b.cx) <= 14);
        if (parent) {
          parent.text = `${parent.text} ${b.text}`;
        } else {
          titleCandidates.push(b);
        }
      }
      const xTitle = titleCandidates.length === 1 ? titleCandidates[0].text : null;
      facts.axes.push(buildAxis("x", "bottom", xTicks, xTitle, xGrid, xGridColor));
    }

    // Title from remaining top-of-chart text if not already set.
    if (!facts.title) {
      const topTexts = texts
        .filter((t) => !used.has(t) && t.y + t.height <= panel.y + 4)
        .sort((a, b) => b.font_size_px - a.font_size_px || a.y - b.y);
      if (topTexts.length) facts.title = topTexts[0].text;
    }
  }

  xpvCountBoxes(facts, rules);
  xpvCountErrorBars(facts, rules);
  xpvFinishPoints(facts);
  xpvLabelBars(facts);
  return facts;
}

function xpvUplotFacts(root) {
  const titleEl = root.querySelector(".u-title");
  const title = titleEl ? titleEl.textContent.trim() || null : null;
  const overEl = root.querySelector(".u-over");
  const panelRect = overEl ? xpvPageRect(overEl) : null;

  let legend = null;
  const legendEl = root.querySelector(".u-legend");
  if (legendEl) {
    const rows = Array.from(legendEl.querySelectorAll("tr.u-series"));
    const items = [];
    rows.forEach((row, idx) => {
      if (row.classList.contains("u-off")) return;
      const labelEl = row.querySelector(".u-label");
      const text = labelEl ? labelEl.textContent.trim() : "";
      if (!text) return;
      const markerEl = row.querySelector(".u-marker");
      let color = null;
      if (markerEl) {
        const inlineBorder = markerEl.style.borderColor;
        const inlineBg = markerEl.style.backgroundColor;
        const cs = getComputedStyle(markerEl);
        const bw = parseFloat(cs.borderTopWidth) || parseFloat(cs.borderWidth) || 0;
        if (inlineBorder) color = cs.borderTopColor || inlineBorder;
        else if (inlineBg) color = cs.backgroundColor || inlineBg;
        else if (bw > 0 && cs.borderTopColor && !/rgba\([^)]*,\s*0\)/.test(cs.borderTopColor)) color = cs.borderTopColor;
      } else if (labelEl && labelEl.style.color) {
        color = getComputedStyle(labelEl).color;
      }
      // uPlot renders series[0] (the X-axis cursor row) first with an empty marker.
      if (idx === 0 && !color && rows.length > 1) return;
      items.push({ text, color });
    });
    legend = xpvLegendFromItems(items, xpvPageRect(legendEl));
  }

  const canvas = root.querySelector(".u-wrap canvas") || root.querySelector("canvas");
  return xpvCanvasFactsFromLog(root, canvas, { title, panelRect, legend });
}

// ---------------------------------------------------------------- pixels (canvas, img)

// Distinct chromatic colours covering at least `minShare` of the drawn area.
function xpvPixelPalette(source, width, height, minShare = 0.002) {
  try {
    const w = Math.max(1, Math.min(400, Math.round(width)));
    const h = Math.max(1, Math.round((height / width) * w));
    const c = document.createElement("canvas");
    c.width = w;
    c.height = h;
    const ctx = c.getContext("2d", { willReadFrequently: true });
    ctx.drawImage(source, 0, 0, w, h);
    const px = ctx.getImageData(0, 0, w, h).data;
    const counts = new Map();
    let total = 0;
    for (let i = 0; i < px.length; i += 4) {
      if (px[i + 3] < 200) continue;
      total += 1;
      const r = px[i] >> 3;
      const g = px[i + 1] >> 3;
      const b = px[i + 2] >> 3;
      const key = (r << 10) | (g << 5) | b;
      counts.set(key, (counts.get(key) || 0) + 1);
    }
    const out = [];
    for (const [key, n] of counts) {
      if (n / total < minShare) continue;
      const r = ((key >> 10) & 31) * 8 + 4;
      const g = ((key >> 5) & 31) * 8 + 4;
      const b = (key & 31) * 8 + 4;
      const max = Math.max(r, g, b);
      const min = Math.min(r, g, b);
      if (max - min < 24) continue;
      out.push({ color: `rgb(${r}, ${g}, ${b})`, share: n / total });
    }
    // Anti-aliasing and transparency blend one series colour with the background:
    // merge buckets that share a hue into the dominant one.
    const hueOf = (c) => {
      const [r, g, b] = c.match(/\d+/g).map((v) => parseInt(v, 10) / 255);
      const max = Math.max(r, g, b);
      const min = Math.min(r, g, b);
      if (max === min) return 0;
      let h;
      if (max === r) h = ((g - b) / (max - min)) % 6;
      else if (max === g) h = (b - r) / (max - min) + 2;
      else h = (r - g) / (max - min) + 4;
      return (h * 60 + 360) % 360;
    };
    out.sort((a, b) => b.share - a.share);
    const merged = [];
    for (const c of out) {
      const h = hueOf(c.color);
      const near = merged.find((m) => { const d = Math.abs(m.hue - h); return Math.min(d, 360 - d) < 12; });
      if (near) near.share += c.share;
      else merged.push({ ...c, hue: h });
    }
    return merged;
  } catch (_) {
    return [];
  }
}

function xpvChartFacts(root, backend) {
  try {
    if (backend === "vega") return root.querySelector("svg") ? xpvVegaFacts(root) : null;
    if (backend === "plotly") return xpvPlotlyFacts(root);
    if (backend === "echarts") return xpvEchartsFacts(root);
    if (backend === "uplot") return xpvUplotFacts(root);
    if (backend === "observable-plot") return xpvPlotFacts(root);
    if (backend === "matplotlib") return xpvMplFacts(root);
  } catch (err) {
    const f = xpvEmptyFacts();
    f.error = String(err && err.message ? err.message : err).slice(0, 200);
    return f;
  }
  return null;
}
