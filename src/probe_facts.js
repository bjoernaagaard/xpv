// Per-evaluation adapters for the ChartFacts wire contract in probe_metrics.rs.
const probeFacts = (() => {
  const { views, canvasLogs, isTransparentColor, matrixRotationDeg } = window.__xpvProbeHook;

  function xpvEmptyFacts() {
    return {
      title: null,
      panels: [],
      axes: [],
      marks: {},
      bars: [],
      points: { count: 0, min_opacity: 1, edge_touching: 0, size_mode: null, sizes_vary: false },
      overlaid_bar_groups: 0,
      lines: [],
      legend: null,
      direct_labels: false,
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
      error: null,
    };
  }

  function asList(value) {
    return Array.isArray(value) ? value : value == null ? [] : [value];
  }

  function isText(value) {
    return typeof value === "string" && value.trim().length > 0;
  }

  function stringOrNull(value) {
    return isText(value) ? value : null;
  }

  function finiteOr(value, fallback) {
    return Number.isFinite(value) ? value : fallback;
  }

  function finiteDomain(lo, hi) {
    return Number.isFinite(lo) && Number.isFinite(hi) ? [lo, hi] : null;
  }

  function minOf(items, value = Number) {
    let min = Infinity;
    for (const item of items) min = Math.min(min, value(item));
    return min;
  }

  function maxOf(items, value = Number) {
    let max = -Infinity;
    for (const item of items) max = Math.max(max, value(item));
    return max;
  }

  function pageRect(r) {
    return { x: r.left + window.scrollX, y: r.top + window.scrollY, width: r.width, height: r.height };
  }

  function rectOf(el) {
    return pageRect(el.getBoundingClientRect());
  }

  function xpvCenter(rect) {
    return { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 };
  }

  function xpvInside(rect, outer, pad = 1) {
    const c = xpvCenter(rect);
    return c.x >= outer.x - pad && c.x <= outer.x + outer.width + pad && c.y >= outer.y - pad && c.y <= outer.y + outer.height + pad;
  }

  // Tick and table labels must match in full. Stripping arbitrary prefixes turns Q1 into 1.
  function numericTextValue(text) {
    const s = String(text ?? "").trim();
    if (!/^[-+−]?\s*[$€£¥]?\s*\d+(?:[,\s]\d{3})*(?:\.\d+)?(?:e[-+]?\d+)?\s*%?$/i.test(s)) return null;
    return finiteOr(Number(s.replace("−", "-").replace(/[$€£¥,%\s]/g, "")), null);
  }

  function parseRgba(c) {
    if (!c || c === "transparent") return null;
    const m = c.match(/^rgba?\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)(?:\s*,\s*([\d.]+))?\s*\)$/);
    if (!m) return null;
    return [parseFloat(m[1]), parseFloat(m[2]), parseFloat(m[3]), m[4] === undefined ? 1 : parseFloat(m[4])];
  }

  let canvasBaseRgba;
  function defaultCanvasRgba() {
    if (canvasBaseRgba !== undefined) return canvasBaseRgba;
    canvasBaseRgba = [255, 255, 255, 1];
    const root = document.documentElement;
    if (!root) return canvasBaseRgba;
    const probe = document.createElementNS(root.namespaceURI, root instanceof SVGElement ? "g" : "div");
    probe.style.cssText = "position:fixed;width:0;height:0;visibility:hidden;pointer-events:none;background-color:Canvas;";
    root.appendChild(probe);
    try {
      const bg = getComputedStyle(probe).backgroundColor;
      const parsed = parseRgba(xpvNormalizeCssColor(bg));
      if (parsed && parsed[3] >= 0.999) canvasBaseRgba = parsed;
    } finally {
      probe.remove();
    }
    return canvasBaseRgba;
  }

  function effectiveBg(el) {
    const layers = [];
    let base = null;
    let cur = el;
    while (cur && cur.nodeType === 1) {
      const bg = getComputedStyle(cur).backgroundColor;
      if (!isTransparentColor(bg)) {
        const rgba = parseRgba(xpvNormalizeCssColor(bg));
        if (!rgba) return bg;
        if (rgba[3] >= 0.999) {
          base = rgba;
          break;
        }
        layers.push(rgba);
      }
      cur = cur.parentElement;
    }
    base ??= defaultCanvasRgba();
    let [r, g, b] = base;
    for (let i = layers.length - 1; i >= 0; i--) {
      const [lr, lg, lb, a] = layers[i];
      r = lr * a + r * (1 - a);
      g = lg * a + g * (1 - a);
      b = lb * a + b * (1 - a);
    }
    return `rgb(${Math.round(r)}, ${Math.round(g)}, ${Math.round(b)})`;
  }

  function opacityChain(el) {
    let alpha = 1;
    for (let cur = el; cur && cur.nodeType === 1; cur = cur.parentElement) {
      // xpv's own near-invisible SVG twin of a Vega canvas stands in for the drawn canvas.
      if (cur.hasAttribute("data-xpv-twin")) break;
      const o = parseFloat(getComputedStyle(cur).opacity);
      if (Number.isFinite(o)) alpha *= o;
    }
    return alpha;
  }

  // Opaque colour the reader sees: `color` (any CSS syntax, normalised by the browser)
  // at `alpha` times its own alpha, painted over the opaque `bg` colour.
  function seenColor(color, alpha, bg) {
    const fg = parseRgba(xpvNormalizeCssColor(color));
    const base = parseRgba(xpvNormalizeCssColor(bg));
    if (!fg || !base) return xpvNormalizeCssColor(color);
    const a = Math.max(0, Math.min(1, fg[3] * alpha));
    const mix = (i) => Math.round(fg[i] * a + base[i] * (1 - a));
    return `rgb(${mix(0)}, ${mix(1)}, ${mix(2)})`;
  }

  function xpvEffectiveStroke(el, panelFill) {
    const cs = getComputedStyle(el);
    // Computed stroke-opacity already includes inherited presentation attributes.
    const alpha = finiteOr(parseFloat(cs.strokeOpacity), 1) * opacityChain(el);
    const page = effectiveBg(el);
    const background = panelFill && CSS.supports("color", panelFill) ? seenColor(panelFill, 1, page) : page;
    return seenColor(cs.stroke, alpha, background);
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
    const pts = labels.map((l) => [dim === "x" ? l.x : l.y, numericTextValue(l.text)]).filter((p) => Number.isFinite(p[1]));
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

  function lineSlopes(points) {
    const slopes = [];
    for (let i = 1; i < points.length; i++) {
      const a = points[i - 1], b = points[i];
      if (!a || !b) continue;
      const dx = Math.abs(b[0] - a[0]);
      const dy = Math.abs(b[1] - a[1]);
      if (Number.isFinite(dx + dy) && dx + dy > 0.5) slopes.push(Math.atan2(dy, dx) * 180 / Math.PI);
    }
    return slopes;
  }

  function xpvVisibleStroke(cs) {
    return cs.stroke !== "none" && !isTransparentColor(cs.stroke) &&
      parseFloat(cs.strokeWidth) > 0 && parseFloat(cs.strokeOpacity) > 0;
  }

  // Retain the adapter's data elements for geometry checks without serializing DOM nodes.
  const svgDataMarks = new WeakMap();
  function rememberMark(facts, el, bar, points) {
    if (!svgDataMarks.has(facts)) svgDataMarks.set(facts, []);
    svgDataMarks.get(facts).push({ el, bar, points });
  }

  function xpvSvgLine(el, facts) {
    const cs = getComputedStyle(el);
    const r = rectOf(el);
    const d = el.getAttribute("d") || "";
    const pts = xpvPolyline(d);
    rememberMark(facts, el, false, pts);
    const ctm = el.getScreenCTM ? el.getScreenCTM() : null;
    let endY = r.y + r.height / 2;
    let slopes = [];
    if (pts && pts.length >= 2 && ctm) {
      const toPage = ([px, py]) => [ctm.a * px + ctm.c * py + ctm.e + window.scrollX, ctm.b * px + ctm.d * py + ctm.f + window.scrollY];
      const page = pts.map(toPage);
      endY = finiteOr(page.at(-1)[1], endY);
      slopes = lineSlopes(page);
    }
    const width = (parseFloat(cs.strokeWidth) || 1) * (ctm ? Math.hypot(ctm.a, ctm.b) : 1);
    const vertices = pts ? pts.length : (d.match(/[MLCSQTAmlcsqta]/g) || []).length;
    facts.lines.push({ color: cs.stroke, width: finiteOr(width, 1), curved: xpvIsCurved(d), end_y: endY, slopes: slopes.slice(0, 400), points: vertices });
    xpvMark(facts, "line");
  }

  function xpvSvgBar(el, facts, panelIndex) {
    rememberMark(facts, el, true, null);
    const cs = getComputedStyle(el);
    const r = rectOf(el);
    facts.bars.push({ x: r.x, y: r.y, width: r.width, height: r.height, fill: cs.fill, opacity: parseFloat(cs.opacity) * parseFloat(cs.fillOpacity || 1), label: null, value: null, panel: panelIndex });
    if ((cs.fill || "").startsWith("url(")) facts.pattern = true;
    xpvMark(facts, "bar");
  }

  function recordPoint(facts, rect, opacity) {
    (facts._pointRects ??= []).push(rect);
    facts.points.count += 1;
    facts.points.min_opacity = Math.min(facts.points.min_opacity, finiteOr(opacity, 1));
    xpvMark(facts, "point");
  }

  function xpvSvgPoint(el, facts) {
    const cs = getComputedStyle(el);
    recordPoint(facts, rectOf(el), parseFloat(cs.opacity) * parseFloat(cs.fillOpacity));
  }

  function xpvVerticalRule(el) {
    const r = rectOf(el);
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
    facts.points.sizes_vary ||= maxOf(rects, (r) => r.width) - minOf(rects, (r) => r.width) > 2;
  }

  function xpvLabelBars(facts) {
    for (const axis of facts.axes) {
      const labels = axis.label_positions;
      delete axis.label_positions;
      if (!labels?.length || axis.scale !== "band") continue;
      for (const b of facts.bars) {
        if (b.label) continue;
        if (axis.panel !== undefined && b.panel !== undefined && axis.panel !== b.panel) continue;
        const c = xpvCenter(b);
        let best = null;
        let bestD = Infinity;
        for (const lp of labels) {
          const d = axis.dim === "x" ? Math.abs(lp.x - c.x) : Math.abs(lp.y - c.y);
          if (d < bestD) { bestD = d; best = lp; }
        }
        const tol = axis.dim === "x" ? Math.max(4, b.width / 2 + 2) : Math.max(4, b.height / 2 + 2);
        if (best && bestD <= tol) b.label = best.text;
      }
    }
  }

  function finishChartMarks(facts, rules) {
    xpvCountBoxes(facts, rules);
    xpvCountErrorBars(facts, rules);
    xpvFinishPoints(facts);
    xpvLabelBars(facts);
  }

  function xpvLegendFromItems(entries, rect) {
    return entries.length ? { entries, x: rect.x, y: rect.y, width: rect.width, height: rect.height } : null;
  }

  function xpvGradientStops(svg, fill) {
    const m = (fill || "").match(/url\(["']?#([^"')]+)/);
    if (!m) return [];
    const grad = svg.ownerDocument.getElementById(m[1]);
    if (!grad) return [];
    return Array.from(grad.querySelectorAll("stop"), (s) => getComputedStyle(s).stopColor).filter(isText);
  }

  // A range traces two varying boundaries in opposite directions. A normal
  // area chart returns along a fixed baseline instead.
  function hasRangeBoundaries(pts) {
    if (!pts || pts.length < 4 || pts.length % 2) return false;
    const upper = pts.slice(0, pts.length / 2);
    const lower = pts.slice(pts.length / 2).reverse();
    return upper.every(([x], i) => x === lower[i][0]) &&
      [upper, lower].every(side => side.some(([, y]) => y !== side[0][1]));
  }

  // ---------------------------------------------------------------- Vega (SVG)

  function xpvVegaFacts(root) {
    const facts = xpvEmptyFacts();
    const svg = root.querySelector('[data-xpv-twin="svg"] svg') ?? root.querySelector("svg.marks") ?? root.querySelector("svg");
    if (!svg) return null;
    const titleText = svg.querySelector("g.role-title-text text");
    facts.title = titleText ? titleText.textContent.trim() : null;
    const backgrounds = Array.from(svg.querySelectorAll("path.background"))
      .filter((p) => !p.closest("g.role-legend, g.role-title, g.role-axis"))
      .map((p) => ({ el: p, rect: rectOf(p) }))
      .filter((b) => b.rect.width > 20 && b.rect.height > 20);
    const leaves = backgrounds.filter((b) => !backgrounds.some((o) => o !== b && o.el.parentElement !== b.el.parentElement && b.el.parentElement.contains(o.el)));
    facts.panels = leaves.map((b) => b.rect);
    for (const b of leaves) {
      const cs = getComputedStyle(b.el);
      if (cs.stroke !== "none" && parseFloat(cs.strokeWidth) > 0 && !isTransparentColor(cs.stroke)) facts.frame = true;
      if (cs.fill !== "none" && !isTransparentColor(cs.fill)) facts.background = cs.fill;
    }
    const panelOf = (rect, dim) => {
      const inside = facts.panels.findIndex((p) => xpvInside(rect, p, 2));
      if (inside >= 0 || !dim) return inside < 0 ? 0 : inside;
      let best = 0;
      let bestOverlap = -Infinity;
      let bestGap = Infinity;
      facts.panels.forEach((p, i) => {
        const overlap = dim === "x"
          ? Math.min(rect.x + rect.width, p.x + p.width) - Math.max(rect.x, p.x)
          : Math.min(rect.y + rect.height, p.y + p.height) - Math.max(rect.y, p.y);
        const gap = dim === "x"
          ? Math.max(p.y - rect.y - rect.height, rect.y - p.y - p.height, 0)
          : Math.max(p.x - rect.x - rect.width, rect.x - p.x - p.width, 0);
        if (overlap > bestOverlap || (overlap === bestOverlap && gap < bestGap)) {
          bestOverlap = overlap;
          bestGap = gap;
          best = i;
        }
      });
      return best;
    };
    for (const axis of svg.querySelectorAll("g.role-axis")) {
      const aria = axis.getAttribute("aria-label") || "";
      const m = aria.match(/^(X|Y)-axis(?: titled '(.*?)')? for an? (?:(linear|log|pow|sqrt|symlog|time|utc|band|point|ordinal|discrete|quantize|threshold) )?scale with (?:values from (.+?) to (.+)|(\d+) values?)/);
      const labels = Array.from(axis.querySelectorAll("g.role-axis-label text")).map((t) => ({ text: t.textContent.trim(), ...xpvCenter(rectOf(t)) }));
      const titleEl = axis.querySelector("g.role-axis-title text");
      const rect = rectOf(axis);
      const grid = Array.from(axis.querySelectorAll("g.role-axis-grid line, g.role-axis-grid path"));
      const gridColor = grid.length ? xpvEffectiveStroke(grid[0], facts.background) : null;
      const dim = m ? m[1].toLowerCase() : (rect.width > rect.height ? "x" : "y");
      // Concatenated views can have identical axis spans. Prefer the group
      // containing the panel background, falling back to geometry for shared axes.
      const owners = leaves.filter((b) => b.el.parentElement.contains(axis));
      const panel = owners.length === 1 ? leaves.indexOf(owners[0]) : panelOf(rect, dim);
      const plot = facts.panels[panel];
      let side = dim === "x" ? "bottom" : "left";
      if (plot) {
        if (dim === "y" && rect.x >= plot.x + plot.width - 2) side = "right";
        if (dim === "x" && rect.y + rect.height <= plot.y + 2) side = "top";
      }
      const scale = m && m[3] ? m[3] : (m && m[6] !== undefined ? "band" : "unknown");
      facts.axes.push({
        dim, side, panel,
        scale: ["discrete", "ordinal", "point"].includes(scale) ? "band" : scale === "utc" ? "time" : scale,
        domain: finiteDomain(numericTextValue(m?.[4]), numericTextValue(m?.[5])),
        title: titleEl ? titleEl.textContent.trim() : (m && m[2]) || null,
        ticks: labels.length,
        labels: labels.map((l) => l.text),
        label_positions: labels,
        grid: grid.length > 0,
        grid_color: gridColor,
      });
    }
    const spec = xpvVegaSpec(root);
    const rules = [];
    for (const g of svg.querySelectorAll("g.role-mark")) {
      const role = (g.getAttribute("aria-roledescription") || "").replace(/ mark container$/, "");
      const cls = g.getAttribute("class") || "";
      const type = role || (cls.match(/mark-(\w+)/) || [])[1] || "";
      const items = Array.from(g.children).filter((c) => c.tagName !== "g" || c.querySelector("path, rect"));
      if (/^(line|trail)$/.test(type) || cls.includes("mark-line")) {
        for (const p of g.querySelectorAll("path")) xpvSvgLine(p, facts);
      } else if (cls.includes("mark-area")) {
        const layer = /layer_(\d+)_marks/.exec(cls);
        const unit = layer ? spec?.layer?.[Number(layer[1])] : spec;
        const ranged = unit?.encoding ? unit.encoding.y2?.field :
          items.some(p => hasRangeBoundaries(xpvPolyline(p.getAttribute("d"))));
        xpvMark(facts, ranged ? "ribbon" : "area", items.length);
      } else if (cls.includes("mark-arc")) {
        xpvMark(facts, "arc", items.length);
      } else if (cls.includes("mark-rect")) {
        const rects = Array.from(g.querySelectorAll(":scope > path, :scope > rect"));
        const sizes = rects.map((p) => rectOf(p));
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
        for (const p of rects) xpvSvgBar(p, facts, panelOf(rectOf(p)));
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
      } else if (cls.includes("mark-shape")) {
        xpvMark(facts, "geo", items.length);
      }
    }
    facts.direct_labels = facts.lines.length > 0 && !!svg.querySelector("g.role-mark.mark-text text");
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
        facts.legend = xpvLegendFromItems(items, rectOf(legend));
      }
    }
    const view = xpvVegaView(root);
    const scales = view && view._runtime ? view._runtime.scales || {} : {};
    for (const op of Object.values(scales)) {
      const value = op && op.value;
      if (typeof value === "function" && typeof value.fitSize === "function" && typeof value.type === "string") facts.projection = value.type;
    }
    if (spec) xpvVegaDetectViolin(spec, view, facts);
    const checked = spec && xpvVegaSeries(spec, facts);
    const marks = svg.querySelectorAll(".role-mark:is(.mark-line, .mark-area, .mark-rule) :is(path, line)");
    const panels = new Map();
    for (const mark of marks) {
      const panel = panelOf(rectOf(mark));
      if (!panels.has(panel)) panels.set(panel, []);
      panels.get(panel).push(mark);
    }
    for (const [panel, items] of panels) {
      xpvSvgSeries(facts, panel, items, facts.legend, facts.title, checked);
    }
    finishChartMarks(facts, rules);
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
    } catch {
      // Embed hosts may supply malformed JSON.
      return null;
    }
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
      // Vega throws when the compiled dataset has a different name.
      try { rows = view.data("source_0"); } catch { return; }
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

  function xpvVegaView(root) {
    return views.find((v) => {
      const c = typeof v.container === "function" ? v.container() : null;
      return c && (root === c || root.contains(c) || c.contains(root));
    });
  }

  // Layers share axes. Concatenated views and facet values define distinct distributions.
  function xpvVegaSeries(spec, facts) {
    const families = new Map();
    const checked = {axes: new Set(), quantiles: new Set(), layers: new Map()};
    const signed = new Set();
    const references = new Set();
    let nextPanel = 1;
    function visit(unit, panel, inherited, data, title, facets, layer) {
      if (!facts.projection && isText(unit.projection?.type)) facts.projection = unit.projection.type;
      const encoding = {...inherited, ...unit.encoding};
      // Raw rows do not describe the rendered observations after a transform.
      data = unit.transform?.length ? null : unit.data ?? data;
      title = unit.title?.text ?? unit.title ?? title;
      const scales = unit.resolve?.scale;
      const independent = scales?.x === "independent" || scales?.y === "independent";
      for (const [i, child] of (unit.layer ?? []).entries()) {
        visit(child, independent && i > 0 ? nextPanel++ : panel, encoding, data, title, facets, i);
      }
      const concat = unit.hconcat ?? unit.vconcat ?? unit.concat ?? [];
      for (const [i, child] of concat.entries()) {
        visit(child, i === 0 ? panel : nextPanel++, encoding, data, title, facets);
      }
      if (unit.spec) {
        const facet = unit.facet;
        const fields = [facet, facet?.row, facet?.column].map(c => c?.field).filter(Boolean);
        visit(unit.spec, panel, encoding, data, title, facets.concat(fields));
      }
      const mark = unit.mark;
      const type = mark?.type ?? mark;
      if (!mark || mark.opacity === 0 || mark.strokeOpacity === 0 || mark.strokeWidth === 0 ||
          mark.stroke === "transparent" || encoding.opacity?.value === 0) return;
      const rows = data?.values ?? spec.datasets?.[data?.name];
      if (type === "rule") {
        for (const dim of ["x", "y"]) {
          const field = encoding[dim]?.field;
          const zero = encoding[dim]?.datum === 0 || (field && Array.isArray(rows) && rows.some(r => r[field] === 0));
          if (zero && !encoding[dim + "2"]) references.add(panel + dim);
        }
        return;
      }
      if (!["line", "area", "point", "circle"].includes(type)) return;
      const {x, y, y2} = encoding;
      if (layer != null) checked.layers.set(panel + ":" + layer, y?.field);
      if (type === "line" && (mark.interpolate ?? spec.config?.line?.interpolate ?? "linear") === "linear" &&
          [y?.field, y?.title, y?.axis?.title, title, unit.name].some(xpvStepSeries)) {
        xpvMark(facts, "interpolated_step");
      }
      if (!Array.isArray(rows) || !y?.field || x?.aggregate || y.aggregate) return;
      const fields = [encoding.color, encoding.stroke, encoding.strokeDash, ...asList(encoding.detail),
        encoding.facet, encoding.row, encoding.column].map(c => c?.field).filter(Boolean);
      const groups = new Map();
      for (const row of rows) {
        if (row[y.field] == null || (x?.field && row[x.field] == null) || (y2?.field && row[y2.field] == null)) continue;
        const key = JSON.stringify([...facets, ...fields].map(f => row[f]));
        if (!groups.has(key)) groups.set(key, []);
        groups.get(key).push(row);
      }
      for (const group of groups.values()) {
        const xs = x?.field ? group.map(r => r[x.field]) : null;
        const ys = group.map(r => r[y.field]);
        for (const [dim, values] of [["x", xs], ["y", ys]]) {
          const channel = encoding[dim];
          if (!values || (channel.type && channel.type !== "quantitative") ||
              (channel.scale?.type ?? "linear") !== "linear") continue;
          if (values.some(Number.isFinite)) checked.axes.add(panel + dim);
          if (values.some(v => Number.isFinite(v) && v < 0) && values.some(v => Number.isFinite(v) && v > 0)) {
            signed.add(panel + dim);
          }
          if (type === "line" && values.length >= 2 && values.every(v => v === 0)) references.add(panel + dim);
        }
        if (!xs) continue;
        const labels = fields.map(f => group[0][f]);
        const names = [unit.name, y.title, y.field, ...labels];
        const interval = y2?.field && names.find(s => isText(s) && INTERVAL_LABEL.test(s));
        const name = interval || names.find(s => isText(s) && QUANTILE_LABEL.test(s));
        const key = [panel, x.field, ...facets.map(f => group[0][f]), ...labels.filter(l => l !== name)];
        if (interval) {
          checked.quantiles.add(panel);
          const bounds = group.map(r => [r[y.field], r[y2.field]].sort((a, b) => a - b));
          xpvInterval(families, key, interval, xs, bounds);
          continue;
        }
        if (name) {
          checked.quantiles.add(panel);
          xpvQuantile(families, key, {name, x: xs, y: ys});
        }
        if (y2?.field) {
          xpvQuantile(families, key, {name: y2.field, x: xs, y: group.map(r => r[y2.field])});
        }
      }
    }
    visit(spec, 0, {}, null, null, []);
    for (const levels of families.values()) {
      if (xpvCrosses(levels)) xpvMark(facts, "crossed_quantile");
    }
    for (const axis of signed) {
      if (!references.has(axis)) xpvMark(facts, "unreferenced_axis");
    }
    return checked;
  }

  function xpvSvgSeries(facts, panel, elements, legend, title, checked = null) {
    const families = new Map();
    const lines = [];
    const references = [];
    const yAxis = facts.axes.find(a => a.panel === panel && a.dim === "y");
    const ticks = yAxis?.label_positions ?? [];
    const first = ticks[0], last = ticks.at(-1);
    // SVG y increases downward unless the numeric axis is reversed.
    const sign = first && (last.y - first.y) * (numericTextValue(last.text) - numericTextValue(first.text)) > 0 ? 1 : -1;
    for (const el of elements) {
      const cs = getComputedStyle(el);
      const box = rectOf(el);
      if (cs.visibility !== "visible" || opacityChain(el) === 0 || (!box.width && !box.height)) continue;
      const stroke = xpvVisibleStroke(cs);
      const d = el.getAttribute("d");
      const band = /[Zz]\s*$/.test(d) && cs.fill !== "none" && parseFloat(cs.fillOpacity) > 0;
      if (!stroke && !band) continue;
      if (stroke && (!box.width || !box.height)) references.push(box);
      const color = band ? cs.fill : cs.stroke;
      const entries = legend?.entries.filter(e => e.color === color) ?? [];
      const aria = el.getAttribute("aria-label");
      const fields = aria?.split(/;\s*|:\s*/);
      const declared = fields?.find(s => QUANTILE_LABEL.test(s) || INTERVAL_LABEL.test(s));
      const layer = checked && /layer_(\d+)_marks/.exec(el.parentElement.getAttribute("class"));
      const field = layer && checked.layers.get(panel + ":" + layer[1]);
      const name = el.getAttribute("data-series") ?? el.querySelector("title")?.textContent ??
        (entries.length === 1 ? entries[0].text : declared ?? field ?? aria);
      const points = el.points ? Array.from(el.points, p => [p.x, p.y]) : xpvPolyline(d);
      if (box.width && box.height && (points?.length || el.matches("line"))) lines.push(box);
      if (!points?.length || /[Mm].*[Mm]/s.test(d)) continue;
      if (!band && !checked && [title, name, yAxis?.title].some(xpvStepSeries) &&
          points.some(([x, y], i) => i && x !== points[i - 1][0] && y !== points[i - 1][1])) {
        xpvMark(facts, "interpolated_step");
      }
      if (checked?.quantiles.has(panel) || !(band ? INTERVAL_LABEL : QUANTILE_LABEL).test(name)) continue;
      const matrix = el.getScreenCTM();
      const page = points.map(([x, y]) => new DOMPoint(x, y).matrixTransform(matrix));
      if (band) {
        const bounds = new Map();
        for (const {x, y} of page) {
          const [lo, hi] = bounds.get(x) ?? [Infinity, -Infinity];
          bounds.set(x, [Math.min(lo, sign * y), Math.max(hi, sign * y)]);
        }
        xpvInterval(families, panel, name, [...bounds.keys()], [...bounds.values()]);
      } else {
        xpvQuantile(families, panel, {name, x: page.map(p => p.x), y: page.map(p => sign * p.y)});
      }
    }
    for (const levels of families.values()) {
      if (xpvCrosses(levels)) xpvMark(facts, "crossed_quantile");
    }
    for (const axis of facts.axes) {
      if (axis.panel !== panel || checked?.axes.has(panel + axis.dim) || !["linear", "unknown"].includes(axis.scale)) continue;
      const dim = axis.dim;
      const size = dim === "y" ? "height" : "width";
      const values = axis.label_positions.map(l => [numericTextValue(l.text), l[dim]]);
      const neg = values.find(([v]) => v < 0);
      const pos = values.find(([v]) => v > 0);
      if (!neg || !pos) continue;
      const zero = values.find(([v]) => v === 0)?.[1] ??
        neg[1] - neg[0] * (pos[1] - neg[1]) / (pos[0] - neg[0]);
      // Tick text centers can differ from their tick marks by a few pixels.
      if (lines.some(b => b[dim] < zero - 2 && b[dim] + b[size] > zero + 2) &&
          !references.some(b => b[size] === 0 && Math.abs(b[dim] - zero) <= 2)) {
        xpvMark(facts, "unreferenced_axis");
      }
    }
  }

  const INTERVAL_LABEL = /^(?:(.+?)[ _-]+)?(\d{1,2})%\s*(PI|CI)$/i;

  function xpvInterval(families, panel, name, x, bounds) {
    const match = INTERVAL_LABEL.exec(name);
    if (!match) return;
    const [, model, coverage, kind] = match;
    for (const [i, side] of ["lo", "hi"].entries()) {
      xpvQuantile(families, panel, {
        name: side + "_" + coverage, legendgroup: [model, kind], x, y: bounds.map(b => b[i]),
      });
    }
  }

  function xpvStepSeries(label) {
    return typeof label === "string" &&
      /^step$|(?:^|[^a-z0-9])(?:ecdf|staircase|bid[ _-]+curve|empirical[ _-]+cdf|piecewise[ _-]+constant|step[ _-]+(?:series|curve|function|fn|values|y)|(?:auction|plot|y)[ _-]+step)(?:$|[^a-z0-9])/i.test(label);
  }

  const QUANTILE_LABEL = /^(?:(.+?)[ _-]+)?(?:q(\d{2}|100)|(lo|hi|lower|upper)[ _-](\d{1,2})%?|(lower|upper))$/i;

  // Group only declared quantile levels of the same model on the same axes.
  function xpvQuantile(families, subplot, trace) {
    if (!isText(trace.name) || !trace.y) return;
    const match = QUANTILE_LABEL.exec(trace.name.trim());
    if (!match) return;
    const [, model, q, side, coverage, bound] = match;
    const family = q ? "quantile" : side ? "interval" : "bounds";
    const key = JSON.stringify([subplot, trace.legendgroup, model, family]);
    if (!families.has(key)) families.set(key, new Map());
    const levels = families.get(key);
    // Wider intervals have smaller lower bounds and larger upper bounds.
    const level = q ? Number(q) : (/^lo/i.test(side ?? bound) ? -1 : 1) * Number(coverage ?? 1);
    // Duplicate levels leave the estimator identity ambiguous.
    if (!levels || levels.has(level)) {
      families.set(key, null);
      return;
    }
    const samples = new Map();
    for (let i = 0; i < trace.y.length; i++) {
      const x = trace.x ? trace.x[i] : (trace.x0 ?? 0) + i * (trace.dx ?? 1);
      if (x == null || !Number.isFinite(trace.y[i])) continue;
      samples.set(x, samples.has(x) ? null : trace.y[i]);
    }
    levels.set(level, samples);
  }

  function xpvCrosses(levels) {
    if (!levels || levels.size < 2) return false;
    const lower = new Map();
    for (const level of Array.from(levels.keys()).sort((a, b) => a - b)) {
      for (const [x, y] of levels.get(level)) {
        if (y == null) continue;
        if (lower.get(x) > y) return true;
        lower.set(x, y);
      }
    }
    return false;
  }

  // ---------------------------------------------------------------- Plotly

  function xpvVisibleLine(trace) {
    return trace.mode?.includes("lines") && trace.line?.width !== 0 &&
      !isTransparentColor(trace.line?.color ?? "black");
  }

  function xpvSignedAxes(axes, layout, subplot, t) {
    if (!t.mode?.includes("markers") && !xpvVisibleLine(t) && (!t.fill || t.fill === "none")) return;
    for (const dim of ["x", "y"]) {
      const key = subplot + dim;
      const id = t[dim + "axis"] || dim;
      const other = dim === "x" ? t.yaxis || "y" : t.xaxis || "x";
      const axis = layout[dim + "axis" + id.slice(1)];
      const values = t[dim];
      const paired = t[other[0]];
      if (axes.has(key) || axis?.type !== "linear" || !values?.some) continue;
      const plotted = (v, i) => Number.isFinite(v) && (!paired || paired[i] != null);
      if (values.some((v, i) => plotted(v, i) && v < 0) &&
          values.some((v, i) => plotted(v, i) && v > 0)) axes.set(key, {axis, id, other});
    }
  }

  function xpvZeroReference(layout, {axis, id, other}, traces) {
    const dim = id[0];
    const perpendicular = other[0];
    if (axis.visible !== false && axis.zeroline && axis.zerolinewidth !== 0 &&
        !isTransparentColor(axis.zerolinecolor ?? "black")) return true;
    if (traces.some((t) => t.opacity !== 0 && xpvVisibleLine(t) &&
        (t[dim + "axis"] ?? dim) === id && (t[perpendicular + "axis"] ?? perpendicular) === other &&
        t[dim]?.length >= 2 && t[dim].every?.((v) => v === 0))) return true;
    return (layout.shapes || []).some((s) =>
      s.type === "line" && s.visible !== false && s.opacity !== 0 &&
      s.line?.width !== 0 && !isTransparentColor(s.line?.color ?? "black") &&
      (s[dim + "ref"] ?? dim) === id && s[dim + "0"] === 0 && s[dim + "1"] === 0 &&
      [other, other + " domain", "paper"].includes(s[perpendicular + "ref"] ?? perpendicular) &&
      s[perpendicular + "0"] !== s[perpendicular + "1"]);
  }

  function xpvPlotlyFacts(gd) {
    const facts = xpvEmptyFacts();
    const L = gd._fullLayout || {};
    const data = (gd._fullData ?? []).filter((t) => t.visible !== false && t.visible !== "legendonly");
    const titleText = stringOrNull(L.title?.text);
    facts.title = titleText && !/^Click to enter/.test(titleText) ? titleText : null;
    const drags = Array.from(gd.querySelectorAll(".draglayer .nsewdrag"));
    facts.panels = drags.map((d) => rectOf(d));
    const annotations = (L.annotations || []).filter((a) => isText(a.text));
    const axisKeys = Object.keys(L).filter((k) => /^[xy]axis\d*$/.test(k));
    const placeholder = (t) => !isText(t) || /^Click to enter/.test(t);
    let mirrors = 0;
    axisKeys.forEach((key) => {
      const ax = L[key];
      if (!ax || ax.visible === false) return;
      const dim = key[0];
      const id = ax._id || dim;
      const labels = Array.from(gd.querySelectorAll(`.${CSS.escape(id)}tick text`), (t) => t.textContent.trim()).filter(Boolean);
      let title = ax.title && !placeholder(ax.title.text) ? ax.title.text : null;
      if (!title && dim === "y") {
        const ann = annotations.find((a) => a.xref === "paper" && a.yref === "paper" && a.y >= 1 && a.x <= 0.05);
        if (ann) title = ann.text;
      }
      const panel = Math.max(0, axisKeys.filter((k) => k[0] === dim && !L[k].overlaying).indexOf(key));
      facts.axes.push({
        dim, side: ax.side || (dim === "x" ? "bottom" : "left"), panel: ax.overlaying ? 0 : panel,
        scale: ["category", "multicategory"].includes(ax.type) ? "band" : ax.type === "date" ? "time" : ax.type || "unknown",
        domain: ax.range?.length === 2 ? finiteDomain(Number(ax.range[0]), Number(ax.range[1])) : null,
        title, ticks: labels.length, labels,
        grid: !!ax.showgrid, grid_color: ax.gridcolor || null, overlaying: ax.overlaying || null,
        matches: ax.matches || null,
      });
      if (ax.mirror && ax.showline) mirrors++;
    });
    facts.frame = mirrors >= 2;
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
        facts.legend = xpvLegendFromItems(items, rectOf(leg.querySelector(".bg") || leg));
      }
    }
    const previousScatter = new Map();
    const quantiles = new Map();
    const signedAxes = new Map();
    let spline = false;
    for (const t of data) {
      const type = t.type;
      const mode = t.mode || "";
      if (type === "bar" || type === "histogram") {
        const shape = t.marker?.pattern?.shape;
        if (Array.isArray(shape) ? shape.some(Boolean) : shape) facts.pattern = true;
        if (t.error_y && t.error_y.visible) facts.error_bars += (t.y || []).length;
      } else if (type === "scatter" || type === "scattergl") {
        if (mode.includes("lines") && t.line?.shape === "spline") spline = true;
        const subplot = (t.xaxis || "x") + (t.yaxis || "y");
        if (t.opacity !== 0 && !t.stackgroup) {
          xpvQuantile(quantiles, subplot, t);
          if (xpvVisibleLine(t) && (t.line?.shape ?? "linear") === "linear" && xpvStepSeries(t.name) &&
              t.y?.some((y, i) => i > 0 && Number.isFinite(y) && Number.isFinite(t.y[i - 1]) &&
                y !== t.y[i - 1] && (!t.x || t.x[i] !== t.x[i - 1]))) {
            xpvMark(facts, "interpolated_step");
          }
          xpvSignedAxes(signedAxes, L, subplot, t);
        }
        // Without a preceding curve Plotly falls back to filling to zero.
        const previous = previousScatter.get(subplot);
        const interval = t.fill === "tonexty" && previous && !previous.stackgroup && !t.stackgroup;
        if (interval) xpvMark(facts, "ribbon");
        else if (t.fill && t.fill !== "none") xpvMark(facts, "area");
        previousScatter.set(subplot, t);
        if (mode.includes("markers")) {
          const m = t.marker || {};
          const op = Array.isArray(m.opacity) ? minOf(m.opacity) : (m.opacity ?? 1) * (t.opacity ?? 1);
          facts.points.min_opacity = Math.min(facts.points.min_opacity, finiteOr(op, 1));
          if (Array.isArray(m.size)) {
            facts.points.sizes_vary = true;
            facts.points.size_mode = m.sizemode || "diameter";
          }
          if (t.error_y && t.error_y.visible) facts.error_bars += (t.y || []).length;
        }
        if (mode.includes("text") && mode.includes("markers")) {
          const nText = Array.isArray(t.text) ? t.text.length : isText(t.text) ? 1 : 0;
          if (nText) xpvMark(facts, "text", nText);
        }
      } else if (type === "pie") {
        xpvMark(facts, "arc", (t.values || []).length);
      } else if (type === "heatmap" || type === "contour") {
        const rows = t.z && typeof t.z.length === "number" ? Array.from(t.z) : [];
        const cells = rows.reduce((n, r) => n + (r && typeof r.length === "number" ? r.length : 1), 0);
        if (cells) xpvMark(facts, "cell", cells);
        facts.continuous_colors = asList(t.colorscale).map((stop) => stop?.[1]).filter(isText);
        facts.continuous_ordered = facts.continuous_colors.length > 0;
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
      if (!xpvVisibleStroke(getComputedStyle(p)) || !p.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
      xpvSvgLine(p, facts);
      if (spline) facts.lines[facts.lines.length - 1].curved = true;
    }
    for (const p of gd.querySelectorAll(".scatterlayer .points path.point")) xpvSvgPoint(p, facts);
    facts.panels.forEach((p, i) => facts.bars.forEach((b) => { if (xpvInside(b, p, 2)) b.panel = i; }));
    let barIndex = 0;
    data.filter((t) => t.type === "bar").forEach((t) => {
      const categories = (t.orientation === "h" ? t.y : t.x) ?? [];
      const values = t.orientation === "h" ? t.x : t.y;
      // Plotly multicategory traces store one array per hierarchy level.
      const nested = Array.isArray(categories[0]);
      const ticks = nested ? categories[0] : categories;
      ticks.forEach((tick, i) => {
        const bar = facts.bars[barIndex++];
        if (!bar) return;
        bar.label = nested ? categories.map((level) => level[i]).join(" / ") : String(tick);
        bar.value = values?.[i] == null ? null : finiteOr(Number(values[i]), null);
      });
    });
    const dataNotes = annotations.filter((a) => a.xref !== "paper" && !/ domain$/.test(a.xref || ""));
    if (dataNotes.length && facts.lines.length) facts.direct_labels = true;
    xpvFinishPoints(facts);
    for (const levels of quantiles.values()) {
      if (xpvCrosses(levels)) xpvMark(facts, "crossed_quantile");
    }
    for (const axis of signedAxes.values()) {
      if (!xpvZeroReference(L, axis, data)) xpvMark(facts, "unreferenced_axis");
    }
    return facts;
  }

  // ---------------------------------------------------------------- ECharts (canvas)

  function echartsValue(item) {
    return item && typeof item === "object" && !Array.isArray(item) ? item.value : item;
  }

  function echartsRect(rect, box, dx = 0, dy = 0) {
    if (!rect) return null;
    const x = box.x + dx + rect.x;
    const y = box.y + dy + rect.y;
    const { width, height } = rect;
    return [x, y, width, height].every(Number.isFinite) ? { x, y, width, height } : null;
  }

  function echartsText(facts, text, style, role, rotate = 0) {
    if (!isText(text)) return;
    facts.texts.push(text);
    facts.virtual_texts.push({
      text: text.slice(0, 80),
      font_size_px: finiteOr(parseFloat(style?.fontSize), 12),
      color: stringOrNull(style?.color) ?? "#333",
      rotation_deg: Math.abs(finiteOr(rotate, 0)),
      role,
    });
  }

  function echartsExtent(model, key, index) {
    const scale = model?.getComponent?.(key, index)?.axis?.scale;
    const extent = scale?.getExtent?.();
    return finiteDomain(extent?.[0], extent?.[1]);
  }

  function echartsCategoryLabels(ax, model, key, index) {
    const direct = (ax?.data ?? []).map(echartsValue).filter((v) => v != null).map(String);
    if (direct.length) return direct;
    const scale = model?.getComponent?.(key, index)?.axis?.scale;
    if (!scale) return [];
    const ticks = scale.getTicks?.() ?? [];
    if (typeof scale.getLabel === "function" && ticks.length) {
      return ticks.map((tick) => scale.getLabel(tick)).filter((v) => v != null).map(String);
    }
    const cats = scale.getCategories?.() ?? scale._ordinalMeta?.categories;
    return Array.isArray(cats) ? cats.filter((v) => v != null).map(String) : [];
  }

  function echartsSeriesRows(model, series, seriesIndex) {
    if (Array.isArray(series.data) && series.data.length) {
      return { data: series.data, list: null, count: series.data.length };
    }
    const list = model?.getSeriesByIndex?.(seriesIndex)?.getData?.();
    const count = typeof list?.count === "function" ? list.count() : 0;
    return { data: null, list, count };
  }

  function echartsListPairs(list, count) {
    if (!list || count <= 0) return [];
    const xDim = list.mapDimension?.("x") ?? list.dimensions?.[0];
    const yDim = list.mapDimension?.("y") ?? list.dimensions?.[1];
    if (xDim == null || yDim == null) return [];
    const pairs = [];
    for (let idx = 0; idx < count; idx++) {
      pairs.push([list.get(xDim, idx), list.get(yDim, idx)]);
    }
    return pairs;
  }

  function echartsAxes(facts, options, model) {
    for (const key of ["xAxis", "yAxis"]) {
      asList(options[key]).forEach((ax, i) => {
        if (!ax || ax.show === false) return;
        const dim = key[0];
        const axisType = ax.type || model?.getComponent?.(key, i)?.axis?.type;
        const category = axisType === "category";
        const labels = category
          ? echartsCategoryLabels(ax, model, key, i)
          : (ax.data ?? []).map(echartsValue).filter((v) => v != null).map(String);
        const labelStyle = ax.axisLabel ?? {};
        for (const text of labels.slice(0, 60)) echartsText(facts, text, labelStyle, "tick", labelStyle.rotate);
        echartsText(facts, ax.name, ax.nameTextStyle, "axis-title");
        const scale = model?.getComponent?.(key, i)?.axis?.scale;
        const ticks = category
          ? (labelStyle.interval === 0 ? labels.length : Math.min(labels.length, 12))
          : scale?.getTicks?.()?.length ?? 6;
        facts.axes.push({
          dim, side: ax.position || (dim === "x" ? "bottom" : i === 0 ? "left" : "right"), panel: 0,
          scale: category ? "band" : axisType === "log" ? "log" : axisType === "time" ? "time" : "linear",
          domain: category ? null : echartsExtent(model, key, i),
          title: stringOrNull(ax.name), ticks, labels,
          grid: !!ax.splitLine && ax.splitLine.show !== false && (!!ax.splitLine.show || !category),
          grid_color: asList(ax.splitLine?.lineStyle?.color).find(isText) ?? null,
        });
      });
    }
  }

  function echartsLine(facts, inst, model, series, seriesIndex, color, categories, box) {
    const { data: rawData, list, count } = echartsSeriesRows(model, series, seriesIndex);
    const data = rawData ?? echartsListPairs(list, count);
    const page = [];
    let endY = null;
    let lastValue = null;
    for (const [index, item] of data.entries()) {
      const value = echartsValue(item);
      const pair = Array.isArray(value) ? value : [categories[index] ?? index, value];
      if (pair[1] == null || !Number.isFinite(Number(pair[1]))) {
        page.push(null);
        continue;
      }
      lastValue = Number(pair[1]);
      let point;
      try {
        // Some coordinate systems reject series-based pixel conversion.
        point = inst.convertToPixel?.({ seriesIndex }, pair);
      } catch {
        point = null;
      }
      const valid = Number.isFinite(point?.[0]) && Number.isFinite(point?.[1]);
      page.push(valid ? point : null);
      if (valid) endY = finiteOr(box.y + point[1], endY);
    }
    facts.lines.push({
      color, width: finiteOr(series.lineStyle?.width, 2), curved: !!series.smooth,
      end_y: endY ?? -(lastValue ?? 0), slopes: lineSlopes(page), points: data.length,
    });
    if (series.endLabel?.show) facts.direct_labels = true;
    xpvMark(facts, "line");
    if (series.areaStyle) xpvMark(facts, "area");
  }

  function echartsScatter(facts, model, series, seriesIndex) {
    const { data: rawData, list, count } = echartsSeriesRows(model, series, seriesIndex);
    const data = rawData ?? echartsListPairs(list, count);
    const xm = echartsExtent(model, "xAxis", series.xAxisIndex ?? 0);
    const ym = echartsExtent(model, "yAxis", series.yAxisIndex ?? 0);
    if (xm && ym) {
      for (const item of data) {
        const v = echartsValue(item);
        if (Array.isArray(v) && (xm.includes(v[0]) || ym.includes(v[1]))) facts.points.edge_touching++;
      }
    }
    facts.points.count += data.length;
    facts.points.min_opacity = Math.min(facts.points.min_opacity, finiteOr(series.itemStyle?.opacity, 1));
    xpvMark(facts, "point", data.length);
    if (typeof series.symbolSize === "function") {
      const sizes = [];
      for (const item of data) {
        const value = echartsValue(item);
        if (value == null) continue;
        let size;
        try {
          // User callbacks can depend on rendering parameters unavailable after layout.
          size = series.symbolSize(value);
        } catch {
          continue;
        }
        if (Number.isFinite(size)) sizes.push(size);
      }
      facts.points.sizes_vary ||= maxOf(sizes) - minOf(sizes) > 2;
      facts.points.size_mode = "diameter";
    }
    if (series.label?.show) xpvMark(facts, "text", data.length);
  }

  function echartsLegend(facts, inst, model, legend, series, palette, box) {
    if (!legend || legend.show === false) return;
    const names = (legend.data?.length ? legend.data.map((d) => d?.name ?? d) : series.map((s) => s.name)).filter(isText);
    const component = model?.getComponent?.("legend");
    let group;
    if (component) {
      try {
        // The private component view may already have been disposed.
        group = inst.getViewOfComponentModel?.(component)?.group;
      } catch {
        group = null;
      }
    }
    const rect = echartsRect(group?.getBoundingRect?.(), box, group?.x, group?.y)
      ?? { x: box.x + box.width - 120, y: box.y, width: 120, height: 40 };
    const entries = names.map((text) => {
      const i = series.findIndex((s) => s.name === text);
      return { text, color: i < 0 ? null : stringOrNull(palette[i % palette.length]) };
    });
    facts.legend = xpvLegendFromItems(entries, rect);
    for (const name of names) echartsText(facts, name, legend.textStyle, "legend");
  }

  // ZRender's display list has the final glyph boxes and styles, including formatted ticks.
  function echartsDrawnTexts(inst, box) {
    let display;
    try {
      display = inst.getZr?.()?.storage?.getDisplayList?.(true);
    } catch {
      // ZRender can dispose its private storage independently of the options.
      return [];
    }
    const texts = [];
    for (const el of display ?? []) {
      const style = el?.style;
      if (el?.invisible || !isText(style?.text)) continue;
      const local = el.getBoundingRect?.()?.clone?.();
      if (!local) continue;
      const transform = el.getComputedTransform?.();
      if (transform) local.applyTransform(transform);
      const rect = echartsRect(local, box);
      if (!rect) continue;
      const angle = Math.abs(finiteOr((el.rotation || el.parent?.rotation) * 180 / Math.PI, 0)) % 360;
      const size = parseFloat(style.font?.match?.(/(\d+(?:\.\d+)?)px/)?.[1] ?? style.fontSize);
      texts.push({
        ...rect, text: style.text.slice(0, 80), role: "canvas",
        font_size_px: finiteOr(size, 12), color: stringOrNull(style.fill) ?? "#333",
        rotation_deg: Math.min(angle, 360 - angle),
      });
      if (texts.length === 400) break;
    }
    return texts;
  }

  function xpvEchartsFacts(root) {
    const inst = window.echarts?.getInstanceByDom?.(root);
    if (!inst) {
      const svg = root.querySelector("svg");
      if (svg) return xpvSvgChartFacts(svg);
      const fallback = xpvCanvasFactsFromLog(root.querySelector("canvas"));
      if (!fallback.background || isTransparentColor(fallback.background)) {
        fallback.background = effectiveBg(root);
      }
      return fallback;
    }
    const facts = xpvEmptyFacts();
    const o = inst.getOption();
    const model = inst.getModel?.();
    const box = rectOf(root);
    const optionBg = stringOrNull(o?.backgroundColor);
    const pageBg = effectiveBg(root);
    facts.background = optionBg && !isTransparentColor(optionBg) ? seenColor(optionBg, 1, pageBg) : pageBg;
    const title = asList(o.title)[0];
    facts.title = stringOrNull(title?.text);
    echartsText(facts, facts.title, title?.textStyle, "title");
    const panel = echartsRect(model?.getComponent?.("grid")?.coordinateSystem?.getRect?.(), box);
    if (panel) facts.panels.push(panel);
    const grid = asList(o.grid)[0];
    facts.frame = !!grid?.show && (grid.borderWidth ?? 1) > 0;
    echartsAxes(facts, o, model);
    facts.animated = !!(asList(o.timeline).length || o.options?.length);
    facts.pattern = !!asList(o.aria)[0]?.decal?.show;
    facts.continuous_colors = asList(asList(o.visualMap)[0]?.inRange?.color).filter(isText);
    facts.continuous_ordered = facts.continuous_colors.length > 0;
    const palette = asList(o.color);
    const series = asList(o.series).filter(Boolean);
    const xAxis0 = asList(o.xAxis)[0];
    const yAxis0 = asList(o.yAxis)[0];
    const horizontalBar = (yAxis0?.type || model?.getComponent?.("yAxis", 0)?.axis?.type) === "category"
      && (xAxis0?.type || model?.getComponent?.("xAxis", 0)?.axis?.type) !== "category";
    const xs = echartsCategoryLabels(xAxis0, model, "xAxis", 0);
    const ys = echartsCategoryLabels(yAxis0, model, "yAxis", 0);
    const categories = horizontalBar ? (ys.length ? ys : xs) : (xs.length ? xs : ys);
    series.forEach((s, i) => {
      const color = stringOrNull(s.itemStyle?.color ?? s.lineStyle?.color ?? palette[i % palette.length]);
      if (isText(s.name)) facts.texts.push(s.name);
      const { data, list, count } = echartsSeriesRows(model, s, i);
      if (s.type === "bar") {
        if (data) {
          data.forEach((item, index) => {
            const value = echartsValue(item);
            facts.bars.push({
              x: 0, y: 0, width: 0, height: 0, panel: 0, opacity: 1,
              fill: stringOrNull(item?.itemStyle?.color ?? color),
              label: categories[index] == null ? null : String(categories[index]),
              value: value == null ? null : finiteOr(Number(value), null),
            });
          });
        } else if (list && count > 0) {
          const valDim = list.mapDimension?.(horizontalBar ? "x" : "y")
            ?? list.mapDimension?.("value")
            ?? list.dimensions?.[1]
            ?? list.dimensions?.[0];
          const catDim = list.mapDimension?.(horizontalBar ? "y" : "x") ?? list.dimensions?.[0];
          for (let index = 0; index < count; index++) {
            const value = valDim != null ? list.get(valDim, index) : null;
            const catRaw = catDim != null ? list.get(catDim, index) : index;
            const label = (typeof catRaw === "number" ? categories[catRaw] : stringOrNull(catRaw))
              ?? categories[index]
              ?? stringOrNull(list.getName?.(index));
            facts.bars.push({
              x: 0, y: 0, width: 0, height: 0, panel: 0, opacity: 1,
              fill: stringOrNull(list.getItemVisual?.(index, "style")?.fill ?? color),
              label: label == null ? null : String(label),
              value: value == null ? null : finiteOr(Number(value), null),
            });
          }
        }
        xpvMark(facts, "bar", count);
        if (s.label?.show) echartsText(facts, "value labels", s.label, "label");
      } else if (s.type === "line") {
        echartsLine(facts, inst, model, s, i, color, xs, box);
      } else if (s.type === "scatter") {
        echartsScatter(facts, model, s, i);
      } else if (s.type === "pie") {
        xpvMark(facts, "arc", count);
        if (data) {
          for (const item of data) if (isText(item?.name)) facts.texts.push(item.name);
        } else if (list) {
          for (let index = 0; index < count; index++) {
            const name = list.getName?.(index);
            if (isText(name)) facts.texts.push(name);
          }
        }
      } else if (s.type === "boxplot") {
        xpvMark(facts, "box", count);
      } else if (s.type === "heatmap") {
        xpvMark(facts, "cell", count);
      } else if (s.type === "gauge") {
        facts.gauge = true;
      }
    });
    const bars = series.filter((s) => s.type === "bar");
    const bins = categories.length > 0 && categories.every((label) => numericTextValue(label) !== null);
    if (bars.length >= 2 && bins && bars.some((s) => s.stack || s.barGap === "-100%")) facts.overlaid_bar_groups = bars.length;
    echartsLegend(facts, inst, model, asList(o.legend)[0], series, palette, box);
    const drawn = echartsDrawnTexts(inst, box);
    if (drawn.length) facts.virtual_texts = drawn;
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
    const grids = { x: gridLines("x"), y: gridLines("y") };
    const yGrid = grids.y.map(rectOf);
    const xGrid = grids.x.map(rectOf);
    const yTicks = groups("y-axis tick").flatMap((g) => Array.from(g.querySelectorAll("path, line"))).map(rectOf);
    const xTicks = groups("x-axis tick").flatMap((g) => Array.from(g.querySelectorAll("path, line"))).map(rectOf);
    const sv = rectOf(svg);
    const left = yGrid.length ? minOf(yGrid, (r) => r.x) : yTicks.length ? maxOf(yTicks, (r) => r.x + r.width) : sv.x;
    const right = yGrid.length ? maxOf(yGrid, (r) => r.x + r.width) : xTicks.length ? maxOf(xTicks, (r) => r.x) : sv.x + sv.width;
    const top = xGrid.length ? minOf(xGrid, (r) => r.y) : yTicks.length ? minOf(yTicks, (r) => r.y) : sv.y;
    const bottom = xGrid.length ? maxOf(xGrid, (r) => r.y + r.height) : xTicks.length ? minOf(xTicks, (r) => r.y) : sv.y + sv.height;
    facts.panels = [{ x: left, y: top, width: Math.max(0, right - left), height: Math.max(0, bottom - top) }];
    for (const dim of ["x", "y"]) {
      const labels = groups(`${dim}-axis tick label`).flatMap((g) => Array.from(g.querySelectorAll("text")))
        .map((t) => ({ text: t.textContent.trim(), ...xpvCenter(rectOf(t)) }))
        .filter((l) => l.text);
      const titleG = groups(`${dim}-axis label`)[0];
      const title = titleG ? titleG.textContent.replace(/[↑↓→←]/g, "").trim() : null;
      if (!labels.length && !title) continue;
      const nums = labels.map((l) => numericTextValue(l.text)).filter(Number.isFinite);
      let scale = nums.length === labels.length && nums.length >= 2 ? "linear" : "band";
      if (scale === "linear") scale = xpvTickScale(labels, dim);
      facts.axes.push({
        dim, side: dim === "x" ? "bottom" : "left", panel: 0, scale,
        domain: nums.length ? [minOf(nums), maxOf(nums)] : null,
        domain_from_ticks: true,
        title: title || null, ticks: labels.length, labels: labels.map((l) => l.text), label_positions: labels,
        grid: grids[dim].length > 0,
        grid_color: grids[dim].length ? xpvEffectiveStroke(grids[dim][0]) : null,
      });
    }
    if (svg.querySelector(':scope > [aria-label="frame"]')) facts.frame = true;
    // Plot attaches scale(name) to the element it returns; r is sqrt (area-true) by default.
    const owner = [root, svg, svg.closest("figure")].find((e) => e && typeof e.scale === "function");
    const r = owner ? owner.scale("r") : null;
    if (r) facts.points.size_mode = r.type === "sqrt" || (r.type === "pow" && r.exponent <= 0.5) ? "area" : "diameter";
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
      }
    }
    facts.direct_labels = facts.lines.length > 0 && facts.marks.text > 0;
    const swatches = Array.from(root.querySelectorAll("[class$='-swatch']"));
    if (swatches.length) {
      const wrap = swatches[0].parentElement;
      const items = swatches.map((s) => {
        const sw = s.querySelector("svg rect, svg");
        return { text: s.textContent.trim(), color: sw ? (getComputedStyle(sw).fill || getComputedStyle(sw).color) : null };
      });
      facts.legend = xpvLegendFromItems(items, rectOf(wrap));
    }
    finishChartMarks(facts, rules);
    return facts;
  }

  // ---------------------------------------------------------------- matplotlib (SVG)

  function xpvMplText(g) {
    const c = Array.from(g.childNodes).find((n) => n.nodeType === 8);
    return c ? c.nodeValue.trim() : g.querySelector("text")?.textContent.trim() ?? "";
  }

  function xpvMplFacts(svg) {
    const facts = xpvEmptyFacts();
    const axesGroups = Array.from(svg.querySelectorAll("g[id^='axes_']"));
    const sup = svg.querySelector(":scope > g > g[id^='text_']");
    if (sup) facts.title = xpvMplText(sup) || null;
    const rules = [];
    axesGroups.forEach((axes, panel) => {
      const bgPatch = axes.querySelector(":scope > g[id^='patch_'] path");
      let plot = bgPatch ? rectOf(bgPatch) : rectOf(axes);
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
        const r = rectOf(p);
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
        const labels = tickGroups.flatMap(t => {
          const label = t.querySelector("g[id^='text_']");
          const text = label && xpvMplText(label);
          const tick = t.querySelector("g[id^='line2d_'] use");
          return text ? [{text, ...xpvCenter(rectOf(tick ?? label))}] : [];
        });
        const titleG = axis.querySelector(":scope > g[id^='text_']");
        let grid = false;
        let gridColor = null;
        for (const t of tickGroups) {
          for (const lg of t.querySelectorAll("g[id^='line2d_'] path")) {
            const r = rectOf(lg);
            const long = dim === "x" ? r.height > plot.height * 0.6 : r.width > plot.width * 0.6;
            if (long) { grid = true; gridColor = xpvEffectiveStroke(lg, facts.background); }
          }
        }
        const logTicks = labels.some((l) => /10\^/.test(l.text)) || xpvTickScale(labels, dim) === "log";
        const nums = labels.map((l) => numericTextValue(l.text.replace(/\$|\\mathdefault|[{}]/g, ""))).filter(Number.isFinite);
        const numeric = nums.length === labels.length && nums.length >= 2;
        const axisRect = rectOf(axis);
        facts.axes.push({
          dim, panel, side: dim === "y" && axisRect.x > plot.x + plot.width / 2 ? "right" : dim === "x" ? "bottom" : "left",
          scale: logTicks ? "log" : numeric ? "linear" : "band",
          domain: numeric ? [minOf(nums), maxOf(nums)] : null, domain_from_ticks: true,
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
          const r = rectOf(p);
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
      let polygons = 0, bands = 0;
      for (const group of axes.querySelectorAll(":scope > g[id^='PolyCollection_'], :scope > g[id^='FillBetweenPolyCollection_']")) {
        // Older Matplotlib versions used PolyCollection for fill_between.
        // The polygon repeats the first and last points of its return edge.
        const pts = xpvPolyline(group.querySelector("path")?.getAttribute("d"));
        if (group.id.startsWith("FillBetweenPolyCollection_") || hasRangeBoundaries(pts?.slice(1, -1))) bands++;
        else polygons++;
      }
      if (bands) xpvMark(facts, "ribbon", bands);
      if (polygons) xpvMark(facts, polygons > 1 ? "violin" : "area", polygons);
      if (axes.querySelector(":scope > g[id^='Poly3DCollection_'], :scope > g[id^='pane']") || /3d/i.test(axes.id)) facts.three_d = true;
      if (axes.querySelector("image")) xpvMark(facts, "cell");
      const legend = axes.querySelector(":scope > g[id^='legend_']") || (panel === 0 ? svg.querySelector("g#figure_1 > g[id^='legend_']") : null);
      if (legend) {
        const texts = Array.from(legend.querySelectorAll("g[id^='text_']"));
        const items = texts.map((t) => {
          const prev = t.previousElementSibling;
          const path = prev ? prev.querySelector("path") : null;
          const style = path && getComputedStyle(path);
          return { text: xpvMplText(t), color: style ? (prev.id.startsWith("patch_") ? style.fill : style.stroke) : null };
        });
        facts.legend = xpvLegendFromItems(items, rectOf(legend));
      }
      const titleG = Array.from(axes.querySelectorAll(":scope > g[id^='text_']")).map(xpvMplText).filter(Boolean);
      const paths = axes.querySelectorAll(":scope > g:is([id^='line2d_'], [id^='LineCollection_'], [id^='FillBetweenPolyCollection_'], [id^='PolyCollection_']) > path");
      xpvSvgSeries(facts, panel, paths, legend && facts.legend, titleG[0] ?? (axesGroups.length === 1 ? facts.title : null));
      if (titleG.length && !facts.title) facts.title = titleG[0];
      if (titleG.length > 1 && facts.lines.length) facts.direct_labels = true;
    });
    finishChartMarks(facts, rules);
    return facts;
  }

  // ---------------------------------------------------------------- Canvas2D + uPlot

  function xpvIsTimeTick(text) {
    const s = String(text || "").trim();
    return /^\d{1,2}:\d{2}(?::\d{2})?(?:\s*(?:am|pm))?(?:\s|$)/i.test(s) ||
      /^\d{1,2}\s*(?:am|pm)\b/i.test(s) ||
      /^\d{4}-\d{2}-\d{2}/.test(s) ||
      /^\d{1,2}\/\d{1,2}(?:\/\d{2,4})?$/.test(s) ||
      /\b(?:Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)\b/i.test(s);
  }

  const xpvColorCache = new Map();
  let xpvColorCtx = null;
  function xpvNormalizeCssColor(color) {
    if (typeof color !== "string") return null;
    const raw = color.trim();
    if (xpvColorCache.has(raw)) return xpvColorCache.get(raw);
    // Chrome serializes sRGB as rgb()/rgba(). Normalize non-sRGB colors (oklch,
    // lab, display-p3) through a browser pixel outside the page's canvas recorder.
    if (/^rgba?\([\d.]+,\s*[\d.]+,\s*[\d.]+(?:,\s*[\d.]+)?\)$/i.test(raw) || !CSS.supports("color", raw)) return raw;
    xpvColorCtx ??= new OffscreenCanvas(1, 1).getContext("2d", { willReadFrequently: true });
    const ctx = xpvColorCtx;
    ctx.clearRect(0, 0, 1, 1);
    // CSS-wide keywords and unresolved var() can pass supports but fail a canvas assignment.
    ctx.fillStyle = "transparent";
    ctx.fillStyle = raw;
    ctx.fillRect(0, 0, 1, 1);
    const [r, g, b, a] = ctx.getImageData(0, 0, 1, 1).data;
    const out = a >= 254 ? `rgb(${r}, ${g}, ${b})` : `rgba(${r}, ${g}, ${b}, ${(a / 255).toFixed(3)})`;
    xpvColorCache.set(raw, out);
    return out;
  }

  function xpvFactsFromGeometry(geom, { pageBg = null, title = null, legend = null, panelRect = null, emitVirtualTexts = true } = {}) {
    const facts = xpvEmptyFacts();
    facts.title = title;
    facts.legend = legend;
    if (panelRect?.width > 10 && panelRect.height > 10) facts.panels.push(panelRect);
    const { cRect, strokes, fills, texts, continuousColors = [] } = geom;
    if (emitVirtualTexts) recordCanvasTexts(facts, texts);
    else for (const t of texts) facts.texts.push(t.text);
    const panel = facts.panels[0] ?? inferCanvasPanel(strokes, cRect, fills);
    if (panel) facts.panels = [panel];
    recordCanvasFills(facts, fills, panel, cRect, pageBg);
    if (continuousColors.length) {
      facts.continuous_colors = continuousColors;
      facts.continuous_ordered = true;
    }
    if (!facts.background || isTransparentColor(facts.background)) facts.background = pageBg;
    const grid = recordCanvasStrokes(facts, strokes, panel);
    if (panel) {
      const used = new Set();
      if (!legend) recordCanvasLegend(facts, strokes, fills, texts, panel, used);
      recordCanvasAxes(facts, texts, panel, grid, used);
      if (facts.lines.length > 0 && !facts.legend) {
        const hasEndLabel = texts.some((t) =>
          !used.has(t) &&
          t.x >= panel.x + panel.width - 12 &&
          facts.lines.some((l) => Math.abs(t.cy - l.end_y) <= 28)
        );
        if (hasEndLabel) facts.direct_labels = true;
      }
    }
    if (geom.svg) {
      const paths = Array.from(geom.svg.querySelectorAll("path, line, polyline"))
        .filter(el => !el.closest("defs, clipPath, .legend, .axis"));
      xpvSvgSeries(facts, 0, paths, facts.legend, facts.title);
    }
    finishChartMarks(facts, grid.rules);
    return facts;
  }

  function svgPathIsRect(pts) {
    if (!pts || pts.length < 4 || pts.length > 5) return false;
    const xs = new Set(pts.map((p) => Math.round(p[0] * 2) / 2));
    const ys = new Set(pts.map((p) => Math.round(p[1] * 2) / 2));
    return xs.size <= 2 && ys.size <= 2;
  }

  function svgGradientColors(svg) {
    const stops = [];
    for (const grad of svg.querySelectorAll("linearGradient")) {
      const cols = Array.from(grad.querySelectorAll("stop"))
        .map((s) => s.getAttribute("stop-color") || getComputedStyle(s).stopColor)
        .filter((c) => c && !isTransparentColor(c))
        .map(xpvNormalizeCssColor);
      if (cols.length >= 2) {
        const dedup = cols.filter((c, idx) => idx === 0 || c !== cols[idx - 1]);
        if (dedup.length > stops.length) {
          stops.length = 0;
          if (dedup.length <= 16) {
            stops.push(...dedup);
          } else {
            for (let k = 0; k < 11; k++) {
              stops.push(dedup[Math.round((k * (dedup.length - 1)) / 10)]);
            }
          }
        }
      }
    }
    return stops;
  }

  function svgPageGeometry(svg) {
    const cRect = rectOf(svg);
    const texts = [];
    for (const t of svg.querySelectorAll("text")) {
      if (t.parentElement?.closest("text")) continue;
      const txt = (t.textContent || "").trim();
      if (!txt) continue;
      const cs = getComputedStyle(t);
      if (cs.display === "none" || cs.visibility === "hidden" || parseFloat(cs.opacity) === 0) continue;
      const fill = cs.fill && cs.fill !== "none" ? cs.fill : cs.color;
      if (!fill || fill === "none" || isTransparentColor(fill) || parseFloat(cs.fillOpacity) === 0) continue;
      const r = rectOf(t);
      if (r.width <= 0 || r.height <= 0) continue;
      const ctm = t.getScreenCTM?.();
      const rot = ctm ? matrixRotationDeg(ctm) : 0;
      texts.push({
        text: txt,
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
        cx: r.x + r.width / 2,
        cy: r.y + r.height / 2,
        font_size_px: Math.max(1, finiteOr(parseFloat(cs.fontSize), 12)),
        color: xpvNormalizeCssColor(fill),
        rotation_deg: rot > 5 ? rot : 0,
      });
    }

    const strokes = [];
    const fills = [];
    const toPage = (ctm, [px, py]) =>
      ctm ? [ctm.a * px + ctm.c * py + ctm.e + window.scrollX, ctm.b * px + ctm.d * py + ctm.f + window.scrollY] : [px, py];

    for (const el of svg.querySelectorAll("path, rect, line, polyline, polygon, circle, ellipse")) {
      if (el.closest("defs, clipPath, mask, pattern, marker")) continue;
      const cs = getComputedStyle(el);
      if (cs.display === "none" || cs.visibility === "hidden") continue;
      const baseOp = opacityChain(el);
      if (baseOp <= 0) continue;
      const tag = el.tagName.toLowerCase();
      const d = tag === "path" ? (el.getAttribute("d") || "") : "";
      const fillRaw = cs.fill;
      const strokeRaw = cs.stroke;
      const fillAlpha = (parseFloat(cs.fillOpacity) || 0) * baseOp;
      const strokeAlpha = (parseFloat(cs.strokeOpacity) || 0) * baseOp;
      const hasFill = !!fillRaw && fillRaw !== "none" && !isTransparentColor(fillRaw) && !fillRaw.startsWith("url(") && fillAlpha > 0;
      const hasStroke = !!strokeRaw && strokeRaw !== "none" && !isTransparentColor(strokeRaw) && !strokeRaw.startsWith("url(") && strokeAlpha > 0 && (parseFloat(cs.strokeWidth) || 0) > 0;
      if (!hasFill && !hasStroke) continue;
      const r = rectOf(el);
      if (r.width <= 0 && r.height <= 0) continue;

      const ctm = el.getScreenCTM?.();
      const isCirclePath = tag === "circle" || tag === "ellipse" || (tag === "path" && /[Aa]/.test(d) && r.width <= 30 && r.height <= 30);
      if (isCirclePath) {
        if (hasFill) {
          fills.push({ color: xpvNormalizeCssColor(fillRaw), alpha: fillAlpha, isRect: false, rect: null, box: r, arcs: 1, totalPts: 2 });
        } else if (hasStroke) {
          strokes.push({
            color: xpvNormalizeCssColor(strokeRaw),
            lineWidth: (parseFloat(cs.strokeWidth) || 1) * (ctm ? Math.hypot(ctm.a, ctm.b) : 1),
            alpha: strokeAlpha,
            curved: true,
            totalPts: 2,
            arcs: 1,
            subpaths: [],
            box: r,
            isOrtho: false,
          });
        }
        continue;
      }

      if (tag === "rect") {
        if (hasFill) {
          fills.push({ color: xpvNormalizeCssColor(fillRaw), alpha: fillAlpha, isRect: true, rect: r, box: r, arcs: 0, totalPts: 4 });
        }
        continue;
      }

      if (tag === "line") {
        if (!hasStroke) continue;
        const p0 = toPage(ctm, [parseFloat(el.getAttribute("x1")) || 0, parseFloat(el.getAttribute("y1")) || 0]);
        const p1 = toPage(ctm, [parseFloat(el.getAttribute("x2")) || 0, parseFloat(el.getAttribute("y2")) || 0]);
        const isOrtho = Math.abs(p1[0] - p0[0]) <= 2 || Math.abs(p1[1] - p0[1]) <= 2;
        strokes.push({
          color: xpvNormalizeCssColor(strokeRaw),
          lineWidth: (parseFloat(cs.strokeWidth) || 1) * (ctm ? Math.hypot(ctm.a, ctm.b) : 1),
          alpha: strokeAlpha,
          curved: false,
          totalPts: 2,
          arcs: 0,
          subpaths: [[p0, p1]],
          box: r,
          isOrtho,
        });
        continue;
      }

      const rawPts = tag === "path" ? xpvPolyline(d) : null;
      const pts = rawPts ? rawPts.map((pt) => toPage(ctm, pt)) : null;
      if (hasFill) {
        const isRect = pts ? svgPathIsRect(pts) : false;
        const totalPts = pts ? pts.length : (d.match(/[MLCSQTAmlcsqta]/g) || []).length;
        fills.push({
          color: xpvNormalizeCssColor(fillRaw),
          alpha: fillAlpha,
          isRect,
          rect: isRect ? r : null,
          box: r,
          arcs: 0,
          totalPts,
        });
      }
      if (hasStroke) {
        const curved = tag === "path" && xpvIsCurved(d);
        const totalPts = pts ? pts.length : (d.match(/[MLCSQTAmlcsqta]/g) || []).length;
        const subpaths = pts && pts.length >= 2 ? [pts] : [];
        const isOrtho = !curved && pts && pts.length === 2 &&
          (Math.abs(pts[1][0] - pts[0][0]) <= 2 || Math.abs(pts[1][1] - pts[0][1]) <= 2);
        strokes.push({
          color: xpvNormalizeCssColor(strokeRaw),
          lineWidth: (parseFloat(cs.strokeWidth) || 1) * (ctm ? Math.hypot(ctm.a, ctm.b) : 1),
          alpha: strokeAlpha,
          curved,
          totalPts,
          arcs: 0,
          subpaths,
          box: r,
          isOrtho,
        });
      }
    }

    return { svg, cRect, strokes, fills, texts, continuousColors: svgGradientColors(svg) };
  }

  function xpvSvgChartFacts(svg) {
    const pageBg = effectiveBg(svg);
    return xpvFactsFromGeometry(svgPageGeometry(svg), { pageBg, emitVirtualTexts: false });
  }

  function xpvPlainSvgSeriesFacts(svg) {
    const full = xpvSvgChartFacts(svg);
    const keep = {};
    for (const key of ["crossed_quantile", "unreferenced_axis", "interpolated_step"]) {
      if (full.marks[key]) keep[key] = full.marks[key];
    }
    if (!Object.keys(keep).length) return null;
    const facts = xpvEmptyFacts();
    facts.marks = keep;
    facts.title =
      svg.closest("figure")?.querySelector("h1, h2, h3, h4")?.textContent?.trim() ||
      full.title ||
      null;
    return facts;
  }

  function xpvCanvasFactsFromLog(canvas, { title = null, legend = null, panelRect } = {}) {
    const pageBg = canvas ? effectiveBg(canvas) : null;
    const log = canvas ? canvasLogs.get(canvas) : null;
    if (!log) {
      const facts = xpvEmptyFacts();
      facts.title = title;
      facts.legend = legend;
      if (panelRect?.width > 10 && panelRect.height > 10) facts.panels.push(panelRect);
      facts.background = pageBg;
      return facts;
    }
    return xpvFactsFromGeometry(canvasPageGeometry(canvas, log), { pageBg, title, legend, panelRect, emitVirtualTexts: true });
  }

  function recordCanvasTexts(facts, texts) {
    for (const { text, font_size_px, color, rotation_deg, x, y, width, height } of texts) {
      facts.texts.push(text);
      facts.virtual_texts.push({ text, font_size_px, color, rotation_deg, role: "canvas", x, y, width, height });
    }
  }

  function canvasPageGeometry(canvas, log) {
    const cRect = rectOf(canvas);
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
        font_size_px: Math.max(1, finiteOr(t.fontSize / sy, 12)),
        color: xpvNormalizeCssColor(t.color || "rgb(0, 0, 0)"),
        rotation_deg: t.rotationDeg || 0,
      };
    });

    // uPlot fills and strokes the same Path2D containing one moveTo/arc pair per point.
    // The diagonals stored by pushArc bound individual markers, never a line series.
    const filledPaths = new Set(log.fills.map((f) => f.arcPath).filter(Boolean));
    const strokes = log.strokes.filter((s) => !filledPaths.has(s.arcPath)).map((s) => {
      const subpaths = s.subpaths.map((sp) => sp.map((p) => [px(p[0]), py(p[1])]));
      const box = s.box ? toRect(s.box) : null;
      const isOrtho = !s.arcs && subpaths.length > 0 && subpaths.every((sp) => {
        if (sp.length !== 2) return false;
        const dx = Math.abs(sp[1][0] - sp[0][0]);
        const dy = Math.abs(sp[1][1] - sp[0][1]);
        return dx <= 2 || dy <= 2;
      });
      return {
        color: xpvNormalizeCssColor(s.color),
        lineWidth: s.lineWidth / sx,
        arcBoxes: s.arcBoxes?.map(toRect),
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
      arcBoxes: f.arcBoxes?.map(toRect),
      rect: f.rect ? toRect(f.rect) : null,
      box: f.box ? toRect(f.box) : null,
      arcs: f.arcs,
      totalPts: f.totalPts,
    }));
    return { cRect, strokes, fills, texts };
  }

  function inferCanvasPanel(strokes, cRect, fills = []) {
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
    const left = hSegs.length ? minOf(hSegs, (s) => s.x1) : minOf(vSegs, (s) => s.x);
    const right = hSegs.length ? maxOf(hSegs, (s) => s.x2) : maxOf(vSegs, (s) => s.x);
    const top = Math.min(minOf(vSegs, (s) => s.y1), minOf(hSegs, (s) => s.y));
    const bottom = Math.max(maxOf(vSegs, (s) => s.y2), maxOf(hSegs, (s) => s.y));
    if (right - left > 20 && bottom - top > 20) {
      return { x: left, y: top, width: right - left, height: bottom - top };
    }
    const boxes = strokes.filter((s) => !s.isOrtho && s.totalPts >= 3 && s.box).map((s) => s.box);
    if (boxes.length) {
      const bounds = boundingRect(boxes);
      if (bounds.width > 20 && bounds.height > 20) return bounds;
    }
    const dataRects = fills
      .filter((f) => f.isRect && f.rect && !(f.rect.width >= cRect.width * 0.85 && f.rect.height >= cRect.height * 0.85))
      .map((f) => f.rect);
    if (dataRects.length >= 2) {
      const bounds = boundingRect(dataRects);
      if (bounds.width > 20 && bounds.height > 20) return bounds;
    }
    return null;
  }

  function boundingRect(rects) {
    const x = minOf(rects, (r) => r.x);
    const y = minOf(rects, (r) => r.y);
    const width = maxOf(rects, (r) => r.x + r.width) - x;
    const height = maxOf(rects, (r) => r.y + r.height) - y;
    return { x, y, width, height };
  }

  function recordCanvasPoints(facts, mark, panel) {
    if (!panel || !mark.arcs) return false;
    const boxes = mark.arcBoxes ?? [mark.box];
    let recorded = false;
    for (const box of boxes) {
      if (box.width > 30 || box.height > 30 || !xpvInside(box, panel, 4)) continue;
      recordPoint(facts, box, mark.alpha);
      recorded = true;
    }
    return recorded;
  }

  function recordCanvasFills(facts, fills, panel, cRect, pageBg) {
    const candidateBars = [];
    for (const f of fills) {
      if (!f.box || recordCanvasPoints(facts, f, panel)) continue;
      if (f.isRect && f.rect) {
        const coversCanvas = f.rect.width >= cRect.width * 0.85 && f.rect.height >= cRect.height * 0.85;
        const coversPanel = panel && f.rect.width >= panel.width * 0.85 && f.rect.height >= panel.height * 0.85;
        if (coversCanvas || coversPanel) {
          const under = facts.background ?? pageBg;
          facts.background = under ? seenColor(f.color, f.alpha, under) : f.color;
          continue;
        }
        const isBarLike =
          (f.rect.width >= 2 && f.rect.height >= 2) ||
          (f.rect.width >= 4 && f.rect.height < 0.5) ||
          (f.rect.height >= 4 && f.rect.width < 0.5);
        if (panel && xpvInside(f.rect, panel, 4) && isBarLike) {
          candidateBars.push({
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
        }
      } else if (!panel && f.arcs >= 1 && f.box.width > 40) {
        xpvMark(facts, "arc");
      } else if (panel && f.totalPts >= 4 && f.arcs === 0 && xpvInside(f.box, panel, 4)) {
        xpvMark(facts, "area");
      }
    }
    const nonZeroBars = candidateBars.filter((b) => b.width >= 2 && b.height >= 2);
    const cols = new Set(nonZeroBars.map((b) => Math.round(b.x / 4)));
    const rows = new Set(nonZeroBars.map((b) => Math.round(b.y / 4)));
    const uniformW = nonZeroBars.length >= 9 && maxOf(nonZeroBars, (b) => b.width) - minOf(nonZeroBars, (b) => b.width) <= 3;
    const uniformH = nonZeroBars.length >= 9 && maxOf(nonZeroBars, (b) => b.height) - minOf(nonZeroBars, (b) => b.height) <= 3;
    if (cols.size >= 3 && rows.size >= 3 && uniformW && uniformH) {
      xpvMark(facts, "cell", nonZeroBars.length);
    } else {
      for (const b of candidateBars) {
        facts.bars.push(b);
        xpvMark(facts, "bar");
      }
    }
  }

  function recordCanvasStrokes(facts, strokes, panel) {
    let xGridColor = null;
    let yGridColor = null;
    let topBorder = false;
    let bottomBorder = false;
    let leftBorder = false;
    let rightBorder = false;
    const rules = [];

    for (const s of strokes) {
      if (!s.box || recordCanvasPoints(facts, s, panel)) continue;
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
            if (!onBottom && (!onTop || !isSingle)) yGridColor ??= s.color;
          } else if (dx <= 2 && dy >= panel.height * 0.8) {
            const x = (p0[0] + p1[0]) / 2;
            if (x < panel.x - 4 || x > panel.x + panel.width + 4) continue;
            const onLeft = Math.abs(x - panel.x) <= 2.5;
            const onRight = Math.abs(x - (panel.x + panel.width)) <= 2.5;
            if (onLeft && isSingle) leftBorder = true;
            else if (onRight && isSingle) rightBorder = true;
            if (!onLeft && (!onRight || !isSingle)) xGridColor ??= s.color;
          } else if (dx <= 2 && dy >= 4 && dy < panel.height * 0.8) {
            const r = { x: Math.min(p0[0], p1[0]), y: Math.min(p0[1], p1[1]), width: Math.max(1, dx), height: dy };
            if (xpvInside(r, panel, 2)) rules.push(r);
          }
        }
        continue;
      }

      if (panel && !s.arcs && s.totalPts >= 3 && xpvInside(s.box, panel, 6)) {
        const endY = s.subpaths.at(-1)?.at(-1)?.[1];
        facts.lines.push({
          color: s.color,
          width: finiteOr(s.lineWidth, 1),
          curved: s.curved,
          end_y: finiteOr(endY, s.box.y + s.box.height / 2),
          slopes: s.subpaths.flatMap(lineSlopes).slice(0, 400),
          points: s.totalPts,
        });
        xpvMark(facts, "line");
      }
    }
    if (topBorder && bottomBorder && leftBorder && rightBorder) facts.frame = true;
    return { xGridColor, yGridColor, rules };
  }

  function recordCanvasLegend(facts, strokes, fills, texts, panel, used) {
    const swatches = [];
    function addSwatch({ box, color }, minWidth, maxWidth, minHeight) {
      if (!box || xpvInside(box, panel)) return;
      if (box.width < minWidth || box.width > maxWidth || box.height < minHeight || box.height > 24) return;
      swatches.push({ ...box, maxX: box.x + box.width, cy: box.y + box.height / 2, color });
    }
    for (const stroke of strokes) addSwatch(stroke, 6, 40, 0);
    for (const fill of fills) addSwatch(fill, 5, 36, 4);
    if (!swatches.length) return;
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
        legBoxes.push(bestSw, t);
      }
    }
    if (legItems.length) facts.legend = xpvLegendFromItems(legItems, boundingRect(legBoxes));
  }

  function canvasAxis(dim, side, tickItems, titleText, gridColor) {
    const sorted = tickItems.slice().sort((a, b) => (dim === "x" ? a.cx - b.cx : a.cy - b.cy));
    const labels = sorted.map((t) => ({ text: t.text, x: t.cx, y: t.cy }));
    const timeCount = sorted.filter((t) => xpvIsTimeTick(t.text)).length;
    const nums = sorted
      .filter((t) => !xpvIsTimeTick(t.text))
      .map((t) => numericTextValue(t.text))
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
      domain: (scale === "linear" || scale === "log") && nums.length >= 2 ? [minOf(nums), maxOf(nums)] : null,
      domain_from_ticks: true,
      title: titleText || null,
      ticks: sorted.length,
      labels: sorted.map((t) => t.text),
      label_positions: labels,
      grid: gridColor !== null,
      grid_color: gridColor,
    };
  }

  function recordCanvasAxes(facts, texts, panel, { xGridColor, yGridColor }, used) {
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
        numericTextValue(t.text) === null &&
        !xpvIsTimeTick(t.text)
      );
      if (topUnit) {
        leftTitle = topUnit.text;
        used.add(topUnit);
      }
    }
    if (leftTicks.length || leftTitle) {
      facts.axes.push(canvasAxis("y", "left", leftTicks, leftTitle, yGridColor));
    }

    const rightZone = texts.filter((t) => !used.has(t) && t.x >= panel.x + panel.width - 12 && t.cy >= panel.y - 12 && t.cy <= panel.y + panel.height + 12);
    const rightRotated = rightZone.filter((t) => t.rotation_deg >= 45);
    const rightTicks = rightZone.filter((t) => t.rotation_deg < 45);
    const rightTitle = rightRotated.length ? rightRotated.map((t) => t.text).join(" ") : null;
    const rightAligned = rightTicks.length >= 2 &&
      (maxOf(rightTicks, (t) => t.x) - minOf(rightTicks, (t) => t.x) <= 12 ||
        maxOf(rightTicks, (t) => t.x + t.width) - minOf(rightTicks, (t) => t.x + t.width) <= 12);
    const rightNumeric = rightTicks.filter((t) => numericTextValue(t.text) !== null).length;
    if ((rightAligned && rightNumeric >= 2) || rightTitle) {
      rightZone.forEach((t) => used.add(t));
      facts.axes.push(canvasAxis("y", "right", rightTicks, rightTitle, null));
    }

    const bottomZone = texts.filter((t) => !used.has(t) && t.y >= panel.y + panel.height - 6 && t.cx >= panel.x - 28 && t.cx <= panel.x + panel.width + 28);
    if (bottomZone.length) {
      bottomZone.forEach((t) => used.add(t));
      const minY = minOf(bottomZone, (t) => t.y);
      const topRow = bottomZone.filter((t) => t.y - minY <= 12);
      const belowRow = bottomZone.filter((t) => t.y - minY > 12);
      const topBottom = maxOf(topRow, (t) => t.y + t.height);
      const lineHeight = Math.max(10, maxOf(topRow, (t) => Math.max(t.height, t.font_size_px)));
      // Cluster lower texts by y so a single centered x-axis title is not merged into a tick.
      const clusters = [];
      for (const b of belowRow.slice().sort((a, b) => a.y - b.y)) {
        const last = clusters.at(-1);
        if (last && b.y - last[0].y <= 12) last.push(b);
        else clusters.push([b]);
      }
      const xTicks = topRow.map((t) => ({ ...t }));
      const titleCandidates = [];
      for (const cluster of clusters) {
        const pairs = cluster.map((b) => ({ b, parent: xTicks.find((t) => Math.abs(t.cx - b.cx) <= 14) }));
        const matched = pairs.filter((p) => p.parent);
        const gap = minOf(cluster, (b) => b.y) - topBottom;
        if (matched.length >= 2 && gap <= lineHeight * 1.35) {
          for (const { b, parent } of pairs) {
            if (parent) parent.text = `${parent.text} ${b.text}`;
            else titleCandidates.push(b);
          }
        } else {
          titleCandidates.push(...cluster);
        }
      }
      const xTitle = titleCandidates.length === 1 ? titleCandidates[0].text : null;
      facts.axes.push(canvasAxis("x", "bottom", xTicks, xTitle, xGridColor));
    }

    if (!facts.title) {
      const topTexts = texts
        .filter((t) => !used.has(t) && t.y + t.height <= panel.y + 4)
        .sort((a, b) => b.font_size_px - a.font_size_px || a.y - b.y);
      if (topTexts.length) facts.title = topTexts[0].text;
    }
  }

  function xpvUplotFacts(root) {
    const titleEl = root.querySelector(".u-title");
    const title = titleEl ? titleEl.textContent.trim() || null : null;
    const overEl = root.querySelector(".u-over");
    const panelRect = overEl ? rectOf(overEl) : null;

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
          else if (bw > 0 && !isTransparentColor(cs.borderTopColor)) color = cs.borderTopColor;
        } else if (labelEl && labelEl.style.color) {
          color = getComputedStyle(labelEl).color;
        }
        // uPlot renders series[0] (the X-axis cursor row) first with an empty marker.
        if (idx === 0 && !color && rows.length > 1) return;
        items.push({ text, color });
      });
      legend = xpvLegendFromItems(items, rectOf(legendEl));
    }

    const canvas = root.querySelector(".u-wrap canvas") || root.querySelector("canvas");
    const facts = xpvCanvasFactsFromLog(canvas, { title, panelRect, legend });
    if (!facts.background || isTransparentColor(facts.background)) facts.background = effectiveBg(root);
    return facts;
  }

  // ---------------------------------------------------------------- pixels (canvas, img)

  // Distinct chromatic colours covering at least `minShare` of the drawn area.
  function xpvPixelPalette(source, width, height, minShare = 0.002) {
    if (!source.width || !source.height) return [];
    const scale = Math.min(1, 400 / width, 400 / height);
    const w = Math.max(1, Math.round(width * scale));
    const h = Math.max(1, Math.round(height * scale));
    const ctx = new OffscreenCanvas(w, h).getContext("2d", { willReadFrequently: true });
    ctx.drawImage(source, 0, 0, w, h);
    let px;
    try {
      px = ctx.getImageData(0, 0, w, h).data;
    } catch (error) {
      // Cross-origin images taint the canvas and forbid pixel reads.
      if (error.name === "SecurityError") return [];
      throw error;
    }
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
  }

  function xpvChartFacts(root, backend) {
    try {
      if (backend === "vega") return xpvVegaFacts(root);
      if (backend === "plotly") return xpvPlotlyFacts(root);
      if (backend === "echarts") return xpvEchartsFacts(root);
      if (backend === "uplot") return xpvUplotFacts(root);
      if (backend === "observable-plot") return xpvPlotFacts(root);
      if (backend === "svg") return xpvPlainSvgSeriesFacts(root);
      if (backend === "matplotlib") return xpvMplFacts(root);
    } catch (err) {
      // Isolate library failures to their figure and report them through ChartFacts.error.
      const f = xpvEmptyFacts();
      f.error = String(err && err.message ? err.message : err).slice(0, 200);
      return f;
    }
    return null;
  }

  return {
    boundingRect, effectiveBg, finiteOr, maxOf, minOf, numericTextValue, opacityChain,
    pageRect, rectOf, seenColor, xpvChartFacts, xpvEmptyFacts, xpvMplText, xpvNormalizeCssColor,
    xpvPixelPalette, xpvVegaView, xpvVisibleStroke, xpvPolyline, svgPathIsRect, svgDataMarks,
  };
})();
