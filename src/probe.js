// One measurement per CDP evaluation. Only the pre-navigation draw log survives it.
async function measureDom() {
  const {
    boundingRect, effectiveBg, finiteOr, maxOf, minOf, numericTextValue, opacityChain,
    pageRect, rectOf, seenColor, xpvChartFacts, xpvEmptyFacts, xpvMplText, xpvNormalizeCssColor,
    xpvPixelPalette, xpvVegaView, xpvVisibleStroke, xpvPolyline, svgPathIsRect, svgDataMarks,
  } = probeFacts;
  const { isTransparentColor, matrixRotationDeg } = window.__xpvProbeHook;
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  const pageW = Math.max(vw, document.documentElement.scrollWidth);
  const pageH = Math.max(vh, document.documentElement.scrollHeight);

  function nthPart(cur) {
    let part = CSS.escape(cur.localName);
    if (cur.parentElement) {
      const siblings = Array.from(cur.parentElement.children).filter((c) => c.tagName === cur.tagName);
      if (siblings.length > 1) part += `:nth-of-type(${siblings.indexOf(cur) + 1})`;
    }
    return part;
  }

  const selectorCache = new Map();
  function selectorOf(el) {
    if (!el || el.nodeType !== 1) return "document";
    if (selectorCache.has(el)) return selectorCache.get(el);
    const parts = [];
    let cur = el;
    while (cur && cur.nodeType === 1 && cur !== document.documentElement) {
      if (cur.id) {
        parts.unshift(`${CSS.escape(cur.localName)}#${CSS.escape(cur.id)}`);
        break;
      }
      parts.unshift(nthPart(cur));
      cur = cur.parentElement;
    }
    if (!parts.length) return "html";
    let sel = parts.join(" > ");
    for (let k = Math.min(4, parts.length); k <= parts.length; k++) {
      const cand = parts.slice(parts.length - k).join(" > ");
      if (document.querySelectorAll(cand).length === 1) {
        sel = cand;
        break;
      }
    }
    selectorCache.set(el, sel);
    return sel;
  }

  // Viewport box that clip-path references on `el` and its ancestors (within `svg`) leave
  // visible, or null when nothing clips it. Plotly clips bars that run past the axis range.
  function clipBox(el, svg) {
    let box = null;
    for (let cur = el; cur && cur !== svg.parentElement; cur = cur.parentElement) {
      const m = /url\(["']?#([^"')]+)/.exec(getComputedStyle(cur).clipPath || "");
      const clip = m && document.getElementById(m[1]);
      const ctm = clip && cur.getScreenCTM();
      if (!ctm) continue;
      let u = null;
      for (const child of clip.children) {
        if (typeof child.getBBox !== "function") continue;
        const bb = child.getBBox();
        const pts = [[bb.x, bb.y], [bb.x + bb.width, bb.y], [bb.x, bb.y + bb.height], [bb.x + bb.width, bb.y + bb.height]]
          .map(([x, y]) => new DOMPoint(x, y).matrixTransform(ctm));
        const r = {
          left: minOf(pts, (p) => p.x), right: maxOf(pts, (p) => p.x),
          top: minOf(pts, (p) => p.y), bottom: maxOf(pts, (p) => p.y),
        };
        u = u ? { left: Math.min(u.left, r.left), right: Math.max(u.right, r.right), top: Math.min(u.top, r.top), bottom: Math.max(u.bottom, r.bottom) } : r;
      }
      if (!u) continue;
      box = box ? { left: Math.max(box.left, u.left), right: Math.min(box.right, u.right), top: Math.max(box.top, u.top), bottom: Math.min(box.bottom, u.bottom) } : u;
    }
    return box;
  }

  function barCoverage(t, b) {
    const w = Math.min(t.right, b.right) - Math.max(t.left, b.left);
    const h = Math.min(t.bottom, b.bottom) - Math.max(t.top, b.top);
    return Math.max(0, w) * Math.max(0, h) / (t.width * t.height);
  }

  // Clip a stroke segment to the inner text box, ignoring grazes at glyph edges.
  function crossesText(t, a, b) {
    const inset = 0.2;
    let lo = 0, hi = 1;
    for (const [axis, start, size] of [["x", t.left, t.width], ["y", t.top, t.height]]) {
      const min = start + inset * size, max = start + (1 - inset) * size;
      const d = b[axis] - a[axis];
      if (!d) {
        if (a[axis] <= min || a[axis] >= max) return false;
        continue;
      }
      const u = (min - a[axis]) / d, v = (max - a[axis]) / d;
      lo = Math.max(lo, Math.min(u, v));
      hi = Math.min(hi, Math.max(u, v));
    }
    return hi > lo;
  }

  function genericMarks(root) {
    return Array.from(root.querySelectorAll("rect, path, polyline, line"), el => {
      let points = null;
      if (el.matches("path")) points = xpvPolyline(el.getAttribute("d"));
      if (el.matches("polyline")) points = Array.from(el.points, p => [p.x, p.y]);
      if (el.matches("line")) points = [[el.x1.baseVal.value, el.y1.baseVal.value], [el.x2.baseVal.value, el.y2.baseVal.value]];
      const bar = el.matches("rect") || (points && svgPathIsRect(points) && /z\s*$/i.test(el.getAttribute("d")));
      return { el, bar, points };
    });
  }

  function countOccludedText(root, figure) {
    const generic = figure.backend === "svg";
    const candidates = generic ? genericMarks(root) : svgDataMarks.get(figure.facts);
    if (!candidates?.length) return 0;
    const excluded = "defs, clipPath, mask, .axis, .tick, .legend, .grid, .role-axis, .role-title, .role-legend, " +
      "g[id^='legend_'], g[id^='matplotlib.axis_'], .xaxislayer-above, .yaxislayer-above, .g-xtitle, .g-ytitle";
    const marks = [];
    for (const { el, bar, points } of candidates) {
      if (el.closest(excluded) || hiddenByStyle(el)) continue;
      const cs = getComputedStyle(el);
      const rect = el.getBoundingClientRect();
      const svg = el.ownerSVGElement;
      if (bar) {
        if (cs.fill === "none" || isTransparentColor(cs.fill) || parseFloat(cs.fillOpacity) * opacityChain(el) < 0.5) continue;
        const frame = svg.getBoundingClientRect();
        if (rect.width >= frame.width * 0.9 && rect.height >= frame.height * 0.9) continue;
        marks.push({ rect, clip: clipBox(el, svg) });
      } else if (xpvVisibleStroke(cs)) {
        // Never join separate subpaths across a missing observation.
        if (el.matches("path") && /[Mm].*[Mm]/s.test(el.getAttribute("d"))) continue;
        const matrix = el.getScreenCTM();
        if (!matrix || !points || points.length < 2) continue;
        if (generic && el.matches("line") && (!rect.width || !rect.height) && !el.matches(".line, .series")) continue;
        marks.push({ rect, clip: clipBox(el, svg), points: points.map(([x, y]) => new DOMPoint(x, y).matrixTransform(matrix)) });
      }
    }
    if (!marks.length) return 0;
    let count = 0;
    for (const el of root.querySelectorAll("text, g[id^='text_']")) {
      if (el.closest(excluded) || hiddenByStyle(el) || textRotationDeg(el)) continue;
      if (el.matches("g") && el.querySelector("text")) continue;
      const label = el.matches("text") ? el.textContent.trim() : xpvMplText(el);
      const t = el.getBoundingClientRect();
      if (!label || !t.width || !t.height) continue;
      const hit = marks.some(({ rect, clip, points }) => {
        if (rect.right < t.left || rect.left > t.right || rect.bottom < t.top || rect.top > t.bottom) return false;
        if (clip && barCoverage(t, clip) < 0.5) return false;
        if (points) return points.some((p, i) => i && crossesText(t, points[i - 1], p));
        const coverage = barCoverage(t, rect);
        return coverage >= 0.25 && !(coverage >= 0.98 && numericTextValue(label) !== null);
      });
      if (hit) count++;
    }
    return count;
  }

  // Filled SVG shapes per <svg>, in paint (document) order, for backdrop lookups.
  const svgShapeCache = new Map();
  function svgShapes(svg) {
    if (svgShapeCache.has(svg)) return svgShapeCache.get(svg);
    const shapes = [];
    for (const el of svg.querySelectorAll("rect, path, circle, ellipse, polygon")) {
      const cs = getComputedStyle(el);
      if (cs.display === "none" || cs.visibility === "hidden") continue;
      const fill = cs.fill;
      if (!fill || fill === "none" || fill.startsWith("url(") || isTransparentColor(fill)) continue;
      const alpha = (parseFloat(cs.fillOpacity) || 0) * opacityChain(el);
      if (alpha <= 0.05) continue;
      shapes.push({ el, rect: el.getBoundingClientRect(), clip: clipBox(el, svg), fill, alpha });
    }
    svgShapeCache.set(svg, shapes);
    return shapes;
  }

  // Background behind an SVG text: the topmost filled shape painted before the text that
  // covers the text's centre, blended over the CSS background; else the CSS background.
  function svgBackdrop(text) {
    const svg = text.ownerSVGElement;
    const cssBg = effectiveBg(svg || text);
    if (!svg) return cssBg;
    const r = text.getBoundingClientRect();
    const cx = r.left + r.width / 2;
    const cy = r.top + r.height / 2;
    let hit = null;
    for (const shape of svgShapes(svg)) {
      if (!(text.compareDocumentPosition(shape.el) & Node.DOCUMENT_POSITION_PRECEDING)) continue;
      const b = shape.rect;
      if (cx < b.left || cx > b.right || cy < b.top || cy > b.bottom) continue;
      const c = shape.clip;
      if (c && (cx < c.left || cx > c.right || cy < c.top || cy > c.bottom)) continue;
      if (shape.el.isPointInFill && shape.el.tagName.toLowerCase() !== "rect") {
        const ctm = shape.el.getScreenCTM();
        if (ctm) {
          try {
            const pt = new DOMPoint(cx, cy).matrixTransform(ctm.inverse());
            if (!shape.el.isPointInFill(pt)) continue;
          } catch (err) {
            // Singular SVG transforms cannot be inverted. Keep the bounding-box hit.
            if (err?.name !== "InvalidStateError") throw err;
          }
        }
      }
      hit = shape;
    }
    return hit ? seenColor(hit.fill, hit.alpha, cssBg) : cssBg;
  }

  function textRotationDeg(el) {
    // Axis titles follow the axis direction. Matplotlib nests tick labels
    // under tick groups, but places the title directly under the axis.
    if (el.closest(".role-axis-title, g[id^='matplotlib.axis_'] > g[id^='text_']") ||
        Array.from(el.classList).some((name) => /^[xy]\d*title$/.test(name))) return 0;
    let matrix = el.getScreenCTM?.();
    if (!matrix) {
      matrix = new DOMMatrix();
      for (let cur = el; cur; cur = cur.parentElement) {
        const transform = getComputedStyle(cur).transform;
        if (transform !== "none") matrix.preMultiplySelf(new DOMMatrix(transform));
      }
    }
    const angle = matrixRotationDeg(matrix);
    return angle > 5 ? angle : 0;
  }

  function intersect(a, b) {
    const x1 = Math.max(a.x, b.x);
    const y1 = Math.max(a.y, b.y);
    const x2 = Math.min(a.x + a.width, b.x + b.width);
    const y2 = Math.min(a.y + a.height, b.y + b.height);
    return { x: x1, y: y1, width: Math.max(0, x2 - x1), height: Math.max(0, y2 - y1) };
  }

  // Visible box of an element: the page, cut by every ancestor that hides overflow.
  // Inside a scroll container (`auto`/`scroll`) content is reachable, so that axis opens up.
  const OPEN = 1e9;
  const clipCache = new Map();
  function clipBoxOf(el) {
    if (!el || el.nodeType !== 1 || el === document.body || el === document.documentElement) {
      return { x: 0, y: 0, width: pageW, height: pageH };
    }
    if (clipCache.has(el)) return clipCache.get(el);
    let box = clipBoxOf(el.parentElement);
    const cs = getComputedStyle(el);
    const r = rectOf(el);
    const scrolls = (v) => v === "auto" || v === "scroll";
    const hides = (v) => v === "hidden" || v === "clip";
    if (scrolls(cs.overflowX)) box = { ...box, x: -OPEN, width: 2 * OPEN };
    if (scrolls(cs.overflowY)) box = { ...box, y: -OPEN, height: 2 * OPEN };
    if (hides(cs.overflowX)) box = intersect(box, { x: r.x, y: box.y, width: r.width, height: box.height });
    if (hides(cs.overflowY)) box = intersect(box, { x: box.x, y: r.y, width: box.width, height: r.height });
    const rectClip = cs.position.match(/absolute|fixed/) && cs.clip && cs.clip.match(/^rect\(([^)]*)\)/);
    if (rectClip) {
      const [top, right, bottom, left] = rectClip[1].split(/[ ,]+/).map((v) => (v === "auto" ? NaN : parseFloat(v)));
      box = intersect(box, {
        x: r.x + (Number.isFinite(left) ? left : 0),
        y: r.y + (Number.isFinite(top) ? top : 0),
        width: (Number.isFinite(right) ? right : r.width) - (Number.isFinite(left) ? left : 0),
        height: (Number.isFinite(bottom) ? bottom : r.height) - (Number.isFinite(top) ? top : 0),
      });
    }
    if (/inset\(\s*50%/.test(cs.clipPath || "")) box = intersect(box, { x: r.x, y: r.y, width: 0, height: 0 });
    clipCache.set(el, box);
    return box;
  }

  // Box the user can see right now: like clipBoxOf, but scroll containers clip too.
  const visibleCache = new Map();
  function visibleBoxOf(el) {
    if (!el || el.nodeType !== 1 || el === document.body || el === document.documentElement) {
      return { x: 0, y: 0, width: pageW, height: pageH };
    }
    if (visibleCache.has(el)) return visibleCache.get(el);
    let box = visibleBoxOf(el.parentElement);
    const cs = getComputedStyle(el);
    if (cs.overflowX !== "visible" || cs.overflowY !== "visible") {
      const r = rectOf(el);
      if (cs.overflowX !== "visible") box = intersect(box, { x: r.x, y: box.y, width: r.width, height: box.height });
      if (cs.overflowY !== "visible") box = intersect(box, { x: box.x, y: r.y, width: box.width, height: r.height });
    }
    visibleCache.set(el, intersect(box, clipBoxOf(el)));
    return visibleCache.get(el);
  }

  function hiddenByStyle(el) {
    if (typeof el.checkVisibility === "function" &&
        !el.checkVisibility({ contentVisibilityAuto: true, opacityProperty: true, visibilityProperty: true })) {
      return true;
    }
    for (let cur = el; cur && cur.nodeType === 1; cur = cur.parentElement) {
      const cs = getComputedStyle(cur);
      if (cs.display === "none" || (cur === el && cs.visibility === "hidden") || parseFloat(cs.opacity) === 0) return true;
      const tag = cur.tagName.toLowerCase();
      if (tag === "details" && !cur.open && cur !== el) {
        const summary = cur.querySelector(":scope > summary");
        if (!summary || !summary.contains(el)) return true;
      }
    }
    return false;
  }

  // ---------- figures ----------

  const figures = [];
  const figureRoots = [];

  function caseLabel(el) {
    const host = el.closest("[data-xpv-case]");
    return host ? host.getAttribute("data-xpv-case") : null;
  }

  function captionOf(el) {
    for (let fig = el.closest("figure"); fig; fig = fig.parentElement && fig.parentElement.closest("figure")) {
      const cap = fig.querySelector(":scope > figcaption");
      if (cap) return (cap.textContent || "").trim().slice(0, 300);
    }
    return null;
  }

  function insideKnown(el) {
    return figureRoots.some((root) => root !== el && root.contains(el));
  }

  function addFigure(root, kind, backend) {
    if (figureRoots.includes(root) || insideKnown(root)) return -1;
    const r = rectOf(root);
    if (r.width <= 0 || r.height <= 0 || hiddenByStyle(root)) return -1;
    figureRoots.push(root);
    figures.push({
      kind,
      backend,
      selector: selectorOf(root),
      x: r.x,
      y: r.y,
      width: r.width,
      height: r.height,
      label: caseLabel(root),
      caption: captionOf(root),
      twin: false,
      facts: null,
    });
    return figures.length - 1;
  }

  function kindOfHost(host) {
    if (host.querySelector("canvas") && !host.querySelector("svg.marks, svg.main-svg")) return "canvas";
    return host.querySelector("svg") ? "svg" : host.querySelector("canvas") ? "canvas" : "html";
  }

  for (const el of document.querySelectorAll(".js-plotly-plot")) addFigure(el, kindOfHost(el), "plotly");
  for (const el of document.querySelectorAll(".vega-embed")) addFigure(el, kindOfHost(el), "vega");
  for (const el of document.querySelectorAll("[_echarts_instance_]")) addFigure(el, kindOfHost(el), "echarts");
  for (const el of document.querySelectorAll(".uplot")) addFigure(el, "canvas", "uplot");
  for (const el of document.querySelectorAll(".recharts-wrapper")) addFigure(el, "svg", "recharts");
  for (const el of document.querySelectorAll("svg[class^='plot-'], svg[class*=' plot-'], figure[class^='plot-']")) {
    addFigure(el, "svg", "observable-plot");
  }
  for (const el of document.querySelectorAll("svg")) {
    if (el.querySelector("g#figure_1, g[id^='figure_']") || /matplotlib/i.test((el.querySelector("metadata") || {}).textContent || "")) {
      addFigure(el, "svg", "matplotlib");
    }
  }
  for (const el of document.querySelectorAll("canvas")) {
    const chartJs = window.Chart && typeof window.Chart.getChart === "function" && window.Chart.getChart(el);
    if (chartJs) addFigure(el, "canvas", "chartjs");
  }
  for (const el of document.querySelectorAll("table")) {
    const backend = el.classList.contains("gt_table")
      ? "great-tables"
      : /^T_/.test(el.id || "")
        ? "pandas-styler"
        : "html-table";
    addFigure(el, "table", backend);
  }
  for (const el of document.querySelectorAll("svg")) {
    if (el.ownerSVGElement || insideKnown(el)) continue;
    const r = el.getBoundingClientRect();
    if (r.width < 120 || r.height < 80) continue;
    if (el.closest("nav, header, button, a, [role='button']")) continue;
    const marks = el.querySelectorAll("rect, path, circle, line, polyline, polygon, ellipse").length;
    const texts = el.querySelectorAll("text").length;
    if (texts && (marks >= 3 || (marks && countOccludedText(el, { backend: "svg" })))) {
      addFigure(el, "svg", "svg");
    }
  }
  for (const el of document.querySelectorAll("canvas")) {
    const r = el.getBoundingClientRect();
    if (r.width >= 120 && r.height >= 80) addFigure(el, "canvas", "canvas");
  }
  for (const el of document.querySelectorAll("img")) {
    const r = el.getBoundingClientRect();
    if (r.width < 160 || r.height < 100 || el.closest("nav, header, a")) continue;
    addFigure(el, "img", "image");
  }

  // A data-xpv-twin SVG gives the Vega adapter the same geometry for canvas and SVG views.
  async function attachVegaTwin(root, figure, twins) {
    const view = xpvVegaView(root);
    if (!view?.toSVG) return null;
    let svgText;
    try {
      svgText = await view.toSVG();
    } catch (err) {
      // Surface detached or broken Vega views through ChartFacts.error instead of dropping them.
      return String(err?.message || err || "Vega view.toSVG() failed").slice(0, 200);
    }
    const canvas = root.querySelector("canvas");
    if (!canvas) return null;
    const twin = document.createElement("div");
    twin.dataset.xpvTwin = "svg";
    const cr = canvas.getBoundingClientRect();
    const rr = root.getBoundingClientRect();
    twin.style.cssText = `position:absolute;left:${cr.left - rr.left}px;top:${cr.top - rr.top}px;opacity:0.001;pointer-events:none;`;
    twin.innerHTML = svgText;
    const reposition = getComputedStyle(root).position === "static";
    twins.push({
      root, twin, reposition, position: root.style.position,
      priority: root.style.getPropertyPriority("position"), hadStyle: root.hasAttribute("style"),
    });
    if (reposition) root.style.position = "relative";
    root.appendChild(twin);
    figure.twin = true;
    return null;
  }

  function figureIndexOf(el) {
    for (let i = 0; i < figureRoots.length; i++) if (figureRoots[i].contains(el)) return i;
    const fig = el.closest("figure");
    if (fig) {
      let match = -1;
      for (let i = 0; i < figureRoots.length; i++) {
        if (fig.contains(figureRoots[i])) {
          if (match !== -1) return null;
          match = i;
        }
      }
      if (match !== -1) return match;
    }
    return null;
  }

  const textItems = [];
  const paletteColors = [];
  let markCount = 0;
  const twins = [];
  try {
    for (const [i, root] of figureRoots.entries()) {
      const figure = figures[i];
      let twinError = null;
      if (figure.backend === "vega" && figure.kind === "canvas") {
        twinError = await attachVegaTwin(root, figure, twins);
      }
      figure.facts = twinError !== null
        ? { ...xpvEmptyFacts(), error: twinError }
        : xpvChartFacts(root, figure.backend);
      const controls = ["plotly", "vega"].includes(figure.backend)
        ? root.querySelectorAll('.modebar, .vega-actions, details[title="Click to view actions"]') : [];
      const visibleControls = Array.from(controls).filter(el => {
        const rect = el.getBoundingClientRect();
        return rect.width > 0 && rect.height > 0 && !hiddenByStyle(el);
      });
      const occluded = countOccludedText(root, figure);
      if (visibleControls.length || occluded) {
        figure.facts ??= xpvEmptyFacts();
        if (visibleControls.length) figure.facts.marks.interactive_control = visibleControls.length;
        if (occluded) figure.facts.marks.occluded_text = occluded;
      }
    }
    measureSvgText();
    measureMatplotlibText();
    measureSvgMarks();
  } finally {
    // CDP captures the screenshot immediately after this probe, including on repeat inspections.
    for (const { root, twin, reposition, position, priority, hadStyle } of twins) {
      twin.remove();
      if (reposition) {
        root.style.setProperty("position", position, priority);
        if (!hadStyle && !root.style.length) root.removeAttribute("style");
      }
    }
  }

  function measureSvgText() {
    for (const svgText of document.querySelectorAll("svg text")) {
      const txt = (svgText.textContent || "").trim();
      if (!txt) continue;
      if (svgText.parentElement && svgText.parentElement.closest("text")) continue;
      if (hiddenByStyle(svgText)) continue;
      const r = rectOf(svgText);
      if (r.width <= 0 || r.height <= 0) continue;
      const cs = getComputedStyle(svgText);
      const fill = cs.fill && cs.fill !== "none" ? cs.fill : cs.color;
      if (isTransparentColor(fill) || parseFloat(cs.fillOpacity) === 0) continue;
      const backdrop = svgBackdrop(svgText);
      textItems.push({
        selector: selectorOf(svgText),
        text: txt.slice(0, 80),
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
        lines: [[r.x, r.y, r.width, r.height]],
        clip: clipBoxOf(svgText.parentElement),
        font_size_px: finiteOr(parseFloat(cs.fontSize), 12),
        font_weight: finiteOr(parseFloat(cs.fontWeight), 400),
        color: seenColor(fill || "rgb(0, 0, 0)", (parseFloat(cs.fillOpacity) || 1) * opacityChain(svgText), backdrop),
        background: backdrop,
        rotation_deg: textRotationDeg(svgText),
        is_svg: true,
        is_code: false,
        figure: figureIndexOf(svgText),
      });
    }
  }

  // Matplotlib SVG draws text as glyph paths. The original string sits in an XML comment.
  function measureMatplotlibText() {
    figureRoots.forEach((root, fi) => {
      if (figures[fi].backend !== "matplotlib") return;
      for (const g of root.querySelectorAll("g[id^='text_']")) {
        const txt = xpvMplText(g);
        if (!txt) continue;
        const r = rectOf(g);
        if (r.width <= 0 || r.height <= 0) continue;
        const inner = g.querySelector("g[transform*='scale']");
        const ctm = inner?.getScreenCTM();
        const use = g.querySelector("use, path");
        const fill = use ? getComputedStyle(use).fill : "rgb(0, 0, 0)";
        textItems.push({
          selector: selectorOf(g),
          text: txt.slice(0, 80),
          x: r.x,
          y: r.y,
          width: r.width,
          height: r.height,
          lines: [[r.x, r.y, r.width, r.height]],
          clip: clipBoxOf(root),
          font_size_px: ctm ? finiteOr(100 * Math.hypot(ctm.a, ctm.b), 12) : 12,
          font_weight: 400,
          color: seenColor(fill, opacityChain(use || g), effectiveBg(root)),
          background: effectiveBg(root),
          rotation_deg: textRotationDeg(inner || g),
          is_svg: true,
          is_code: false,
          figure: fi,
        });
      }
    });
  }

  const walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT);
  const range = document.createRange();
  let node;
  while ((node = walker.nextNode())) {
    const txt = (node.nodeValue || "").trim();
    if (!txt) continue;
    const el = node.parentElement;
    if (!el || el.closest("svg")) continue;
    const tag = el.tagName.toLowerCase();
    if (tag === "script" || tag === "style" || tag === "noscript" || tag === "template") continue;
    if (hiddenByStyle(el)) continue;
    range.selectNodeContents(node);
    const lineRects = Array.from(range.getClientRects())
      .filter((r) => r.width > 0 && r.height > 0)
      .map((r) => pageRect(r));
    if (!lineRects.length) continue;
    const clip = clipBoxOf(el);
    // Visually hidden text (sr-only, collapsed panels) is not drawn: skip it.
    if (clip.width < 2 || clip.height < 2) continue;
    const cs = getComputedStyle(el);
    textItems.push({
      selector: selectorOf(el),
      text: txt.slice(0, 80),
      ...boundingRect(lineRects),
      lines: lineRects.slice(0, 40).map((r) => [r.x, r.y, r.width, r.height]),
      clip,
      visible: visibleBoxOf(el),
      font_size_px: finiteOr(parseFloat(cs.fontSize), 12),
      font_weight: finiteOr(parseFloat(cs.fontWeight), 400),
      color: seenColor(cs.color || "rgb(0, 0, 0)", opacityChain(el), effectiveBg(el)),
      background: effectiveBg(el),
      rotation_deg: textRotationDeg(el),
      is_svg: false,
      is_code: !!el.closest("code, pre, kbd, samp"),
      figure: figureIndexOf(el),
    });
  }

  function measureSvgMarks() {
    const markSelectors = "rect, path, circle, polygon, line, ellipse, polyline, use";
    figureRoots.forEach((root, fi) => {
      if (figures[fi].kind !== "svg" && !figures[fi].twin) return;
      const rr = root.getBoundingClientRect();
      const seenColors = new Map();
      for (const el of root.querySelectorAll(markSelectors)) {
        if (!el.closest("svg")) continue;
        if (el.closest("defs, clipPath, mask, pattern, marker")) continue;
        if (figures[fi].backend === "plotly" && el.closest(".modebar, #symbol")) continue;
        if (el.tagName.toLowerCase() === "use" && el.closest("g[id^='text_']")) continue;
        const r = el.getBoundingClientRect();
        if (r.width <= 0 && r.height <= 0) continue;
        // Plot backgrounds and frames span the whole figure: they are not data marks.
        if (r.width >= rr.width * 0.9 && r.height >= rr.height * 0.9) continue;
        const cs = getComputedStyle(el);
        if (!el.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
        const fill = parseFloat(cs.fillOpacity) > 0 ? cs.fill : "none";
        const stroke = xpvVisibleStroke(cs) ? cs.stroke : "none";
        if (fill === "none" && stroke === "none") continue;
        markCount += 1;
        for (const raw of [fill, stroke]) {
          if (isTransparentColor(raw) || raw === "none" || raw.startsWith("url(")) continue;
          const color = xpvNormalizeCssColor(raw);
          let entry = seenColors.get(color);
          if (!entry) {
            entry = { color, selector: selectorOf(el), area: 0, figure: fi };
            seenColors.set(color, entry);
            paletteColors.push(entry);
          }
          entry.area += Math.max(0, r.width * r.height);
        }
      }
    });
  }

  // Canvas charts and raster images expose no SVG marks: prefer exact series colours
  // when the backend adapter extracted lines/bars, otherwise read pixels.
  for (const [fi, root] of figureRoots.entries()) {
    const f = figures[fi];
    if (f.twin) continue;
    if (f.kind === "canvas" && f.facts) {
      const seriesColors = new Map();
      const panelW = (f.facts.panels && f.facts.panels[0] && f.facts.panels[0].width) || f.width || 400;
      for (const l of f.facts.lines || []) {
        if (!l.color || isTransparentColor(l.color) || l.color === "none") continue;
        const area = Math.max(1, (l.width || 2) * panelW);
        seriesColors.set(l.color, (seriesColors.get(l.color) || 0) + area);
      }
      for (const b of f.facts.bars || []) {
        if (!b.fill || isTransparentColor(b.fill) || b.fill === "none") continue;
        const area = Math.max(1, (b.width || 10) * (b.height || 10));
        seriesColors.set(b.fill, (seriesColors.get(b.fill) || 0) + area);
      }
      if (seriesColors.size > 0) {
        const sel = selectorOf(root.querySelector("canvas") || root);
        for (const [color, area] of seriesColors) {
          paletteColors.push({ color, selector: sel, area, figure: fi });
        }
        continue;
      }
    }
    const sources = f.kind === "canvas" ? (root.matches("canvas") ? [root] : root.querySelectorAll("canvas"))
      : f.kind === "img" ? [root] : f.kind === "svg" ? root.querySelectorAll("image") : [];
    for (const drawable of sources) {
      const r = drawable.getBoundingClientRect();
      if (r.width < 20 || r.height < 20) continue;
      if (drawable instanceof HTMLImageElement) {
        if (!drawable.complete || !drawable.naturalWidth) continue;
      } else if (drawable instanceof SVGImageElement) {
        let timer;
        try {
          await Promise.race([
            drawable.decode(),
            new Promise((_, reject) => {
              timer = setTimeout(() => reject(new Error("decode timeout")), 1000);
            }),
          ]);
        } catch (err) {
          // Broken or stalled SVG images have no readable bitmap.
          if (err?.message === "decode timeout" || err instanceof DOMException) continue;
          throw err;
        } finally {
          clearTimeout(timer);
        }
      }
      for (const c of xpvPixelPalette(drawable, r.width, r.height)) {
        paletteColors.push({ color: c.color, selector: selectorOf(drawable), area: c.share * r.width * r.height, figure: fi });
      }
    }
  }

  // ---------- tables ----------

  const tables = [];
  figureRoots.forEach((tbl, fi) => {
    if (figures[fi].kind !== "table") return;
    const rows = Array.from(tbl.rows);
    let verticalBorders = 0;
    let totalCells = 0;
    let leftAlignedNumbers = 0;
    let totalNumbers = 0;
    let minRowPad = Infinity;
    let minColGap = Infinity;
    const headers = [];
    const rowBgs = [];
    for (const row of rows) {
      const firstDataCell = row.querySelector(":scope > td");
      const firstCell = firstDataCell ?? row.cells[0];
      let rbg = getComputedStyle(row).backgroundColor;
      if (isTransparentColor(rbg) && firstCell) rbg = getComputedStyle(firstCell).backgroundColor;
      const cells = row.cells;
      if (firstDataCell) rowBgs.push(rbg);
      const inBody = row.parentElement.matches("tbody") && !row.querySelector(":scope > [colspan]");
      let prevRightPad = null;
      for (const cell of cells) {
        totalCells += 1;
        const ccs = getComputedStyle(cell);
        const bl = parseFloat(ccs.borderLeftWidth) || 0;
        const br = parseFloat(ccs.borderRightWidth) || 0;
        const isEdge = cell === cells[0] || cell === cells[cells.length - 1];
        if (!isEdge && ((bl > 0 && ccs.borderLeftStyle !== "none") || (br > 0 && ccs.borderRightStyle !== "none"))) {
          verticalBorders += 1;
        }
        const pt = parseFloat(ccs.paddingTop) || 0;
        const pb = parseFloat(ccs.paddingBottom) || 0;
        const pl = parseFloat(ccs.paddingLeft) || 0;
        const pr = parseFloat(ccs.paddingRight) || 0;
        if (inBody) minRowPad = Math.min(minRowPad, pt + pb);
        if (inBody && prevRightPad !== null) minColGap = Math.min(minColGap, prevRightPad + pl);
        prevRightPad = pr;
        const txt = cellText(cell);
        if (cell.tagName.toLowerCase() === "th") {
          headers.push(txt);
        } else if (numericTextValue(txt) !== null && !cell.querySelector("code")) {
          totalNumbers += 1;
          if (ccs.textAlign === "left" || ccs.textAlign === "start") leftAlignedNumbers += 1;
        }
      }
    }
    let alternating = 0;
    for (let i = 1; i < rowBgs.length; i++) if (rowBgs[i] !== rowBgs[i - 1]) alternating += 1;
    const structure = tableStructure(tbl);
    tables.push({
      ...structure,
      selector: selectorOf(tbl),
      figure: fi,
      rows: rows.length,
      total_cells: totalCells,
      vertical_border_cells: verticalBorders,
      zebra_striping: rowBgs.length >= 4 && alternating >= Math.floor(rowBgs.length / 2),
      left_aligned_numbers: leftAlignedNumbers,
      total_numbers: totalNumbers,
      // The wire fields are required numbers. Missing body rows/gaps must pass the cramped-cell check.
      min_padding_px: finiteOr(minRowPad / 2, 0),
      min_row_padding_px: finiteOr(minRowPad, 99),
      min_column_gap_px: finiteOr(minColGap, 99),
      headers,
    });
  });

  function cellText(cell) {
    if (!cell) return "";
    const parts = [];
    const tw = document.createTreeWalker(cell, NodeFilter.SHOW_TEXT);
    let node;
    while ((node = tw.nextNode())) {
      const parent = node.parentElement;
      if (parent && hiddenByStyle(parent)) continue;
      const val = (node.nodeValue || "").trim();
      if (val) parts.push(val);
    }
    return parts.join(" ").replace(/\s+/g, " ").trim();
  }

  function noteTexts(el) {
    if (!el || hiddenByStyle(el)) return [];
    const blocks = Array.from(el.querySelectorAll(":scope > p, :scope > small, :scope > footer, :scope > li")).filter((b) => !hiddenByStyle(b));
    if (blocks.length) return blocks.map((b) => cellText(b).slice(0, 300)).filter(Boolean);
    const text = cellText(el).slice(0, 300);
    return text ? [text] : [];
  }

  function nearbyText(tbl, direction) {
    const host = !tbl.matches(".gt_table") && tbl.parentElement?.children.length === 1 ? tbl.parentElement : tbl;
    let sib = direction === "before" ? host.previousElementSibling : host.nextElementSibling;
    const out = [];
    for (let k = 0; sib && k < 4 && !(direction === "before" && sib.matches("table, figure")); k++) {
      // Doc frameworks wrap headings (Starlight: div.sl-heading-wrapper > h2).
      const heading = /^h[1-6]$/i.test(sib.tagName) || !!sib.querySelector(":scope > h1, :scope > h2, :scope > h3, :scope > h4, :scope > h5, :scope > h6");
      out.push({ tag: sib.tagName.toLowerCase(), heading, text: cellText(sib).slice(0, 300), notes: noteTexts(sib) });
      sib = direction === "before" ? sib.previousElementSibling : sib.nextElementSibling;
    }
    return out;
  }

  function resolveHeaderLabels(headerRows) {
    const grid = [];
    headerRows.forEach((row, r) => {
      grid[r] ??= [];
      let c = 0;
      for (const cell of row.cells) {
        while (grid[r][c] !== undefined) c += 1;
        const text = cellText(cell);
        const rs = Math.max(1, cell.rowSpan || 1);
        const cs = Math.max(1, cell.colSpan || 1);
        for (let dr = 0; dr < rs; dr++) {
          grid[r + dr] ??= [];
          for (let dc = 0; dc < cs; dc++) {
            grid[r + dr][c + dc] = text;
          }
        }
        c += cs;
      }
    });
    const width = maxOf(grid, (row) => row.length);
    const out = [];
    for (let c = 0; c < width; c++) {
      let label = "";
      for (let r = grid.length - 1; r >= 0; r--) {
        if (grid[r]?.[c]) { label = grid[r][c]; break; }
      }
      out.push(label);
    }
    return out;
  }

  function tableStructure(tbl) {
    const captionEl = tbl.querySelector("caption, .gt_heading .gt_title, .gt_title");
    const before = nearbyText(tbl, "before");
    const after = nearbyText(tbl, "after");
    const fig = tbl.closest("figure");
    const figcap = fig && fig.querySelector("figcaption");
    const ariaLabel = (tbl.getAttribute("aria-label") || "").trim();
    const ariaLabelledBy = (tbl.getAttribute("aria-labelledby") || "")
      .split(/\s+/)
      .map((id) => id && document.getElementById(id))
      .filter(Boolean)
      .map(cellText)
      .join(" ")
      .trim();
    const resolvedTitle = [
      captionEl ? cellText(captionEl) : "",
      figcap ? cellText(figcap) : "",
      ariaLabel,
      ariaLabelledBy,
    ].find((t) => t.length > 0) || null;
    const notes = [
      ...Array.from(tbl.querySelectorAll("tfoot, .gt_sourcenote, .gt_footnote")).flatMap(noteTexts),
      ...(figcap ? noteTexts(figcap) : []),
      ...(fig ? Array.from(fig.querySelectorAll(":scope > p, :scope > small, :scope > footer")).flatMap(noteTexts) : []),
      ...after.filter((a) => a.tag === "p" || a.tag === "small" || a.tag === "div" || a.tag === "footer").flatMap((a) => a.notes),
    ];
    const headerRows = Array.from(tbl.tHead?.rows ?? []).filter((r) => !r.querySelector(".gt_title, .gt_subtitle"));
    const headers = resolveHeaderLabels(headerRows);
    const spanners = headerRows.flatMap((row) => Array.from(row.cells)).filter((cell) => cell.colSpan > 1).length;
    const prefixes = Object.create(null);
    for (const h of headers) {
      const m = h.match(/^(.{2,40}?)(?::| - | – )\s*\S/);
      if (m) prefixes[m[1].toLowerCase()] = (prefixes[m[1].toLowerCase()] || 0) + 1;
    }
    const bodyRows = Array.from(tbl.tBodies).flatMap((body) => Array.from(body.rows));
    const maxCells = Math.max(0, maxOf(bodyRows, (r) => r.cells.length));
    const isGroupRow = (r) => r.classList.contains("gt_group_heading_row") || r.classList.contains("group") ||
      (r.cells.length === 1 && maxCells > 1);
    const groupRows = bodyRows.filter(isGroupRow).length;
    const dataRows = bodyRows.filter((r) => r.cells.length && !isGroupRow(r));
    const footRows = Array.from(tbl.tFoot?.rows ?? []).filter((r) => r.cells.length > 1);
    const totalRe = /^(total|sum|all\b|overall|grand total|summary)\b/i;
    const totalRow = [...dataRows, ...footRows].find((r) => totalRe.test(cellText(r.cells[0])));
    const totalRowAlt = tbl.querySelector("tr.gt_grand_summary_row, tr[class*='grand_summary']");
    const totalCandidate = totalRow || totalRowAlt;
    const columns = [];
    for (const row of dataRows) {
      if (row === totalCandidate) continue;
      Array.from(row.cells).forEach((cell, ci) => {
        const col = columns[ci] || (columns[ci] = { texts: [], numeric: 0, blanks: 0, decimals: [], values: [], left_aligned: 0 });
        const t = cellText(cell);
        col.texts.push(t.slice(0, 60));
        if (!t) { col.blanks += 1; return; }
        const value = numericTextValue(t);
        if (Number.isFinite(value)) {
          col.numeric += 1;
          const dec = t.match(/\.(\d+)/)?.[1].length ?? 0;
          col.decimals.push(dec);
          col.values.push(value);
          const align = getComputedStyle(cell).textAlign;
          if (align === "left" || align === "start") col.left_aligned += 1;
        }
      });
    }
    let total = null;
    if (totalCandidate?.cells.length) {
      const ref = dataRows.find((r) => r !== totalCandidate);
      const sig = (r) => {
        const c = r.cells[0];
        const cs = getComputedStyle(c);
        const rs = getComputedStyle(r);
        const ps = r.parentElement ? getComputedStyle(r.parentElement) : rs;
        return [cs.fontWeight, cs.borderTopWidth, cs.borderTopStyle, rs.borderTopWidth, ps.borderTopWidth, ps.borderTopStyle, cs.backgroundColor, rs.backgroundColor].join("|");
      };
      total = { label: cellText(totalCandidate.cells[0]).slice(0, 40), set_apart: !ref || sig(ref) !== sig(totalCandidate) };
    }
    return {
      caption: resolvedTitle ? resolvedTitle.slice(0, 200) : null,
      heading_before: (before.find((b) => b.heading || (b.tag === "p" && /:$/.test(b.text))) || {}).text || null,
      notes: notes.filter(Boolean).map((n) => n.slice(0, 300)),
      header_rows: headerRows.length,
      spanners,
      header_prefix_repeats: Math.max(0, maxOf(Object.values(prefixes))),
      group_rows: groupRows,
      data_rows: dataRows.filter((r) => r !== totalCandidate).length,
      columns: columns.map((c, i) => ({ header: headers[i] || "", texts: c.texts.slice(0, 200), numeric: c.numeric, blanks: c.blanks, decimals: c.decimals, values: c.values.slice(0, 200), left_aligned: c.left_aligned })),
      total_row: total,
    };
  }

  // ---------- layout ----------

  let contentBox = { minX: vw, minY: vh, maxX: 0, maxY: 0 };
  for (const f of figures) {
    contentBox.minX = Math.min(contentBox.minX, f.x);
    contentBox.minY = Math.min(contentBox.minY, f.y);
    contentBox.maxX = Math.max(contentBox.maxX, f.x + f.width);
    contentBox.maxY = Math.max(contentBox.maxY, f.y + f.height);
  }
  const contentW = Math.max(0, Math.min(vw, contentBox.maxX) - contentBox.minX);
  const contentH = Math.max(0, Math.min(vh, contentBox.maxY) - contentBox.minY);
  const contentAreaRatio = vw * vh > 0 ? (contentW * contentH) / (vw * vh) : 0;

  // Chart-sized drawing surfaces; layered surfaces at one position (Plotly) count once.
  const viewRects = new Set();
  for (const el of document.querySelectorAll("svg, canvas")) {
    if (el.parentElement && el.parentElement.closest("svg")) continue;
    const r = rectOf(el);
    if (r.x + r.width <= 0 || r.y + r.height <= 0) continue;
    if (r.width >= 120 && r.height >= 80) viewRects.add([r.x, r.y, r.width, r.height].map(Math.round).join(","));
  }

  // Interactive multi-card / web-app dashboard shell heuristic for `--profile auto`.
  const hasAppLandmark = !!document.querySelector("header, nav, aside, [role='navigation'], [role='toolbar']");
  const visibleControls = Array.from(
    document.querySelectorAll("button, select, input, [role='tab'], [role='switch']"),
  ).filter((el) => !el.closest(".modebar") && !hiddenByStyle(el)).length;
  const gridCardContainers = document.querySelectorAll(".react-grid-layout, [data-grid], figure, article").length;
  const dashboardShell = figures.some(f => f.facts?.marks.interactive_control) || (hasAppLandmark && visibleControls >= 3) || gridCardContainers >= 2 && visibleControls >= 2;

  return {
    viewport_width: vw,
    viewport_height: vh,
    scroll_width: document.documentElement.scrollWidth,
    scroll_height: document.documentElement.scrollHeight,
    svg_count: figures.filter((f) => f.kind === "svg").length,
    canvas_count: document.querySelectorAll("canvas").length,
    view_count: viewRects.size,
    table_count: tables.length,
    mark_count: markCount,
    content_area_ratio: contentAreaRatio,
    dashboard_shell: dashboardShell,
    figures,
    text_items: textItems,
    palette_colors: paletteColors,
    tables,
  };
}
