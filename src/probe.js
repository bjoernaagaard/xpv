(async () => {
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  const sx = window.scrollX;
  const sy = window.scrollY;
  const pageW = Math.max(vw, document.documentElement.scrollWidth);
  const pageH = Math.max(vh, document.documentElement.scrollHeight);

  // ---------- generic helpers ----------

  function pageRect(r) {
    return { x: r.left + sx, y: r.top + sy, width: r.width, height: r.height };
  }

  function rectOf(el) {
    return pageRect(el.getBoundingClientRect());
  }

  function nthPart(cur) {
    let part = cur.tagName.toLowerCase();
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
      if (cur.id && /^[A-Za-z][\w-]*$/.test(cur.id)) {
        parts.unshift(`${cur.tagName.toLowerCase()}#${cur.id}`);
        break;
      }
      parts.unshift(nthPart(cur));
      cur = cur.parentElement;
    }
    // Keep the shortest unique suffix so locations stay readable.
    let sel = parts.join(" > ");
    for (let k = Math.min(4, parts.length); k <= parts.length; k++) {
      const cand = parts.slice(parts.length - k).join(" > ");
      try {
        if (document.querySelectorAll(cand).length === 1) {
          sel = cand;
          break;
        }
      } catch (_) {
        break;
      }
    }
    selectorCache.set(el, sel);
    return sel;
  }

  function isTransparent(c) {
    return !c || c === "transparent" || c === "rgba(0, 0, 0, 0)" || /rgba\([^)]*,\s*0\)$/.test(c);
  }

  function parseRgba(c) {
    if (!c || c === "transparent") return null;
    const m = c.match(/^rgba?\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)(?:\s*,\s*([\d.]+))?\s*\)$/);
    if (!m) return null;
    return [parseFloat(m[1]), parseFloat(m[2]), parseFloat(m[3]), m[4] === undefined ? 1 : parseFloat(m[4])];
  }

  function effectiveBg(el) {
    const layers = [];
    let base = null;
    let cur = el;
    while (cur && cur.nodeType === 1) {
      const bg = getComputedStyle(cur).backgroundColor;
      if (!isTransparent(bg)) {
        const rgba = parseRgba(bg);
        if (!rgba) return bg;
        if (rgba[3] >= 0.999) {
          base = rgba;
          break;
        }
        layers.push(rgba);
      }
      cur = cur.parentElement;
    }
    if (!base) {
      const rootBg = getComputedStyle(document.documentElement).backgroundColor;
      base = (!isTransparent(rootBg) && parseRgba(rootBg)) || [255, 255, 255, 1];
    }
    let [r, g, b] = base;
    for (let i = layers.length - 1; i >= 0; i--) {
      const [lr, lg, lb, a] = layers[i];
      r = lr * a + r * (1 - a);
      g = lg * a + g * (1 - a);
      b = lb * a + b * (1 - a);
    }
    return `rgb(${Math.round(r)}, ${Math.round(g)}, ${Math.round(b)})`;
  }

  // Product of `opacity` over the element and its ancestors: what the reader sees of it.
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

  // Page box that clip-path references on `el` and its ancestors (within `svg`) leave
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
          left: Math.min(...pts.map((p) => p.x)), right: Math.max(...pts.map((p) => p.x)),
          top: Math.min(...pts.map((p) => p.y)), bottom: Math.max(...pts.map((p) => p.y)),
        };
        u = u ? { left: Math.min(u.left, r.left), right: Math.max(u.right, r.right), top: Math.min(u.top, r.top), bottom: Math.max(u.bottom, r.bottom) } : r;
      }
      if (!u) continue;
      box = box ? { left: Math.max(box.left, u.left), right: Math.min(box.right, u.right), top: Math.max(box.top, u.top), bottom: Math.min(box.bottom, u.bottom) } : u;
    }
    return box;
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
      if (!fill || fill === "none" || fill.startsWith("url(") || isTransparent(fill)) continue;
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
          const pt = new DOMPoint(cx, cy).matrixTransform(ctm.inverse());
          try {
            if (!shape.el.isPointInFill(pt)) continue;
          } catch (_) {
            /* keep the bounding-box hit */
          }
        }
      }
      hit = shape;
    }
    return hit ? seenColor(hit.fill, hit.alpha, cssBg) : cssBg;
  }

  function parseRotationDeg(el) {
    let cur = el;
    for (let depth = 0; cur && cur.nodeType === 1 && depth < 3; depth++) {
      const attr = cur.getAttribute && cur.getAttribute("transform");
      if (attr) {
        const m = attr.match(/rotate\(\s*(-?\d+(?:\.\d+)?)/);
        if (m && Math.abs(parseFloat(m[1])) > 5) return Math.abs(parseFloat(m[1]));
        const mm = attr.match(/matrix\(\s*(-?[\d.e-]+)[ ,]+(-?[\d.e-]+)/);
        if (mm) {
          const angle = Math.abs((Math.atan2(parseFloat(mm[2]), parseFloat(mm[1])) * 180) / Math.PI);
          if (angle > 5) return angle;
        }
      }
      const t = getComputedStyle(cur).transform;
      if (t && t !== "none" && t.startsWith("matrix(")) {
        const nums = t.slice(7, -1).split(",").map((v) => parseFloat(v.trim()));
        if (nums.length >= 2 && Number.isFinite(nums[0]) && Number.isFinite(nums[1])) {
          const angle = Math.abs((Math.atan2(nums[1], nums[0]) * 180) / Math.PI);
          if (angle > 5) return angle;
        }
      }
      if (cur.tagName.toLowerCase() === "svg") break;
      cur = cur.parentElement;
    }
    return 0;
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
      if (cs.display === "none" || cs.visibility === "hidden" || parseFloat(cs.opacity) === 0) return true;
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
    if (marks >= 3 && texts >= 1) addFigure(el, "svg", "svg");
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

  // Vega canvas charts: re-render the captured view as an invisible SVG twin inside the
  // figure, so the SVG adapter and text checks can read it.
  for (let i = 0; i < figureRoots.length; i++) {
    const f = figures[i];
    if (f.backend !== "vega" || f.kind !== "canvas") continue;
    const root = figureRoots[i];
    const view = (window.__xpvVegaViews || []).find((v) => {
      const c = typeof v.container === "function" ? v.container() : null;
      return c && (root === c || root.contains(c) || c.contains(root));
    });
    if (!view) continue;
    try {
      const svgText = await view.toSVG();
      const canvas = root.querySelector("canvas");
      const twin = document.createElement("div");
      twin.setAttribute("data-xpv-twin", "svg");
      const cr = canvas.getBoundingClientRect();
      const rr = root.getBoundingClientRect();
      twin.style.cssText = `position:absolute;left:${cr.left - rr.left}px;top:${cr.top - rr.top}px;opacity:0.001;pointer-events:none;`;
      if (getComputedStyle(root).position === "static") root.style.position = "relative";
      twin.innerHTML = svgText;
      root.appendChild(twin);
      f.twin = true;
    } catch (_) {
      /* view could not render SVG */
    }
  }

  function figureIndexOf(el) {
    for (let i = 0; i < figureRoots.length; i++) if (figureRoots[i].contains(el)) return i;
    return null;
  }

  figureRoots.forEach((root, i) => {
    figures[i].facts = xpvChartFacts(root, figures[i].backend);
  });

  // ---------- text ----------

  const textItems = [];
  const seenSvgText = new Set();

  for (const svgText of document.querySelectorAll("svg text")) {
    const txt = (svgText.textContent || "").trim();
    if (!txt || seenSvgText.has(svgText)) continue;
    // Measure the outermost <text>; skip nested tspans/texts already covered.
    if (svgText.parentElement && svgText.parentElement.closest("text")) continue;
    seenSvgText.add(svgText);
    if (hiddenByStyle(svgText)) continue;
    const r = rectOf(svgText);
    if (r.width <= 0 || r.height <= 0) continue;
    const cs = getComputedStyle(svgText);
    const fill = cs.fill && cs.fill !== "none" ? cs.fill : cs.color;
    if (isTransparent(fill) || parseFloat(cs.fillOpacity) === 0) continue;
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
      font_size_px: parseFloat(cs.fontSize) || 12,
      font_weight: parseFloat(cs.fontWeight) || 400,
      color: seenColor(fill || "rgb(0, 0, 0)", (parseFloat(cs.fillOpacity) || 1) * opacityChain(svgText), backdrop),
      background: backdrop,
      rotation_deg: parseRotationDeg(svgText),
      is_svg: true,
      is_code: false,
      figure: figureIndexOf(svgText),
    });
  }

  // matplotlib SVG draws text as glyph paths; the string sits in an XML comment.
  figureRoots.forEach((root, fi) => {
    if (figures[fi].backend !== "matplotlib") return;
    for (const g of root.querySelectorAll("g[id^='text_']")) {
      const txt = xpvMplText(g);
      if (!txt) continue;
      const r = rectOf(g);
      if (r.width <= 0 || r.height <= 0) continue;
      const inner = g.querySelector("g[transform*='scale']");
      const m = inner && inner.getAttribute("transform").match(/scale\(\s*([\d.]+)/);
      const ctm = g.getScreenCTM();
      const unit = ctm ? Math.hypot(ctm.a, ctm.b) : 1;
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
        font_size_px: m ? parseFloat(m[1]) * 100 * unit : 12,
        font_weight: 400,
        color: seenColor(fill, opacityChain(use || g), effectiveBg(root)),
        background: effectiveBg(root),
        rotation_deg: parseRotationDeg(inner || g),
        is_svg: true,
        is_code: false,
        figure: fi,
      });
    }
  });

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
    const x1 = Math.min(...lineRects.map((r) => r.x));
    const y1 = Math.min(...lineRects.map((r) => r.y));
    const x2 = Math.max(...lineRects.map((r) => r.x + r.width));
    const y2 = Math.max(...lineRects.map((r) => r.y + r.height));
    const cs = getComputedStyle(el);
    textItems.push({
      selector: selectorOf(el),
      text: txt.slice(0, 80),
      x: x1,
      y: y1,
      width: x2 - x1,
      height: y2 - y1,
      lines: lineRects.slice(0, 40).map((r) => [r.x, r.y, r.width, r.height]),
      clip,
      visible: visibleBoxOf(el),
      font_size_px: parseFloat(cs.fontSize) || 12,
      font_weight: parseFloat(cs.fontWeight) || 400,
      color: seenColor(cs.color || "rgb(0, 0, 0)", opacityChain(el), effectiveBg(el)),
      background: effectiveBg(el),
      rotation_deg: parseRotationDeg(el),
      is_svg: false,
      is_code: !!el.closest("code, pre, kbd, samp"),
      figure: figureIndexOf(el),
    });
  }

  // ---------- marks and palette (inside chart figures only) ----------

  const paletteColors = [];
  const seenColors = new Set();
  let markCount = 0;
  const markSelectors = "rect, path, circle, polygon, line, ellipse, polyline";
  figureRoots.forEach((root, fi) => {
    if (figures[fi].kind !== "svg" && !figures[fi].twin) return;
    const rr = root.getBoundingClientRect();
    for (const el of root.querySelectorAll(markSelectors)) {
      if (!el.closest("svg")) continue;
      const r = el.getBoundingClientRect();
      if (r.width <= 0 && r.height <= 0) continue;
      // Plot backgrounds and frames span the whole figure: they are not data marks.
      if (r.width >= rr.width * 0.9 && r.height >= rr.height * 0.9) continue;
      markCount += 1;
      const cs = getComputedStyle(el);
      for (const raw of [cs.fill, cs.stroke]) {
        if (isTransparent(raw) || raw === "none" || raw.startsWith("url(")) continue;
        const key = `${fi}|${raw}`;
        if (seenColors.has(key)) {
          const prev = paletteColors.find((p) => p.figure === fi && p.color === xpvNormalizeCssColor(raw));
          if (prev) prev.area += Math.max(0, r.width * r.height);
          continue;
        }
        seenColors.add(key);
        paletteColors.push({ color: xpvNormalizeCssColor(raw), selector: selectorOf(el), area: Math.max(0, r.width * r.height), figure: fi });
      }
    }
  });

  // Canvas charts and raster images expose no SVG marks: prefer exact series colours
  // when the backend adapter extracted lines/bars, otherwise read pixels.
  figureRoots.forEach((root, fi) => {
    const f = figures[fi];
    const sources = [];
    if (f.twin) return;
    if (f.kind === "canvas" && f.facts) {
      const seriesColors = new Map();
      const panelW = (f.facts.panels && f.facts.panels[0] && f.facts.panels[0].width) || f.width || 400;
      for (const l of f.facts.lines || []) {
        if (!l.color || isTransparent(l.color) || l.color === "none") continue;
        const area = Math.max(1, (l.width || 2) * panelW);
        seriesColors.set(l.color, (seriesColors.get(l.color) || 0) + area);
      }
      for (const b of f.facts.bars || []) {
        if (!b.fill || isTransparent(b.fill) || b.fill === "none") continue;
        const area = Math.max(1, (b.width || 10) * (b.height || 10));
        seriesColors.set(b.fill, (seriesColors.get(b.fill) || 0) + area);
      }
      if (seriesColors.size > 0) {
        const sel = selectorOf(root.querySelector("canvas") || root);
        for (const [color, area] of seriesColors) {
          paletteColors.push({ color, selector: sel, area, figure: fi });
        }
        return;
      }
    }
    if (f.kind === "canvas") sources.push(...(root.tagName.toLowerCase() === "canvas" ? [root] : root.querySelectorAll("canvas")));
    if (f.kind === "img") sources.push(root);
    if (f.kind === "svg") sources.push(...root.querySelectorAll("image"));
    for (const src of sources) {
      const r = src.getBoundingClientRect();
      if (r.width < 20 || r.height < 20) continue;
      let drawable = src;
      if (src.tagName.toLowerCase() === "image") {
        const href = src.getAttribute("href") || src.getAttribute("xlink:href");
        if (!href) continue;
        drawable = new Image();
        drawable.src = href;
        if (!drawable.complete || !drawable.naturalWidth) continue;
      }
      for (const c of xpvPixelPalette(drawable, r.width, r.height)) {
        paletteColors.push({ color: c.color, selector: selectorOf(src), area: c.share * r.width * r.height, figure: fi });
      }
    }
  });

  // ---------- tables ----------

  const tables = [];
  figureRoots.forEach((tbl, fi) => {
    if (figures[fi].kind !== "table") return;
    const rows = Array.from(tbl.querySelectorAll("tr"));
    let verticalBorders = 0;
    let totalCells = 0;
    let leftAlignedNumbers = 0;
    let totalNumbers = 0;
    let minRowPad = 999;
    let minColGap = 999;
    const headers = [];
    const rowBgs = [];
    for (const row of rows) {
      const firstCell = row.querySelector(":scope > td") || row.querySelector(":scope > th");
      let rbg = getComputedStyle(row).backgroundColor;
      if (isTransparent(rbg) && firstCell) rbg = getComputedStyle(firstCell).backgroundColor;
      const cells = Array.from(row.querySelectorAll(":scope > th, :scope > td"));
      if (row.querySelector(":scope > td")) rowBgs.push(rbg);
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
        const inBody = !!cell.closest("tbody") && !row.querySelector(":scope > [colspan]");
        if (inBody) minRowPad = Math.min(minRowPad, pt + pb);
        if (inBody && prevRightPad !== null) minColGap = Math.min(minColGap, prevRightPad + pl);
        prevRightPad = pr;
        const txt = (cell.textContent || "").trim();
        if (cell.tagName.toLowerCase() === "th") {
          headers.push(txt);
        } else if (/^[-+−$€£]?\d{1,3}(?:[,\s]?\d{3})*(?:\.\d+)?%?$/.test(txt) && !cell.querySelector("code")) {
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
      min_padding_px: minRowPad === 999 ? 0 : minRowPad / 2,
      min_row_padding_px: minRowPad === 999 ? 0 : minRowPad,
      min_column_gap_px: minColGap === 999 ? 99 : minColGap,
      headers,
    });
  });

  function cellText(cell) {
    return (cell.textContent || "").replace(/\s+/g, " ").trim();
  }

  function isNumericText(t) {
    return /^[-+−]?[$€£]?\d{1,3}(?:[,\s]?\d{3})*(?:\.\d+)?%?$/.test(t) || /^[-+−]?\d+(?:\.\d+)?(?:e[-+]?\d+)?$/i.test(t);
  }

  function nearbyText(tbl, direction) {
    const host = tbl.closest(".gt_table, div[id]") === tbl ? tbl : tbl.parentElement && tbl.parentElement.children.length === 1 ? tbl.parentElement : tbl;
    let sib = direction === "before" ? host.previousElementSibling : host.nextElementSibling;
    const out = [];
    // Walk back through the section (heading, intro paragraphs) until another table.
    for (let k = 0; sib && k < 4 && !(direction === "before" && sib.matches("table, figure")); k++) {
      // Doc frameworks wrap headings (Starlight: div.sl-heading-wrapper > h2).
      const heading = /^h[1-6]$/i.test(sib.tagName) || !!sib.querySelector(":scope > h1, :scope > h2, :scope > h3, :scope > h4, :scope > h5, :scope > h6");
      out.push({ tag: sib.tagName.toLowerCase(), heading, text: cellText(sib).slice(0, 300) });
      sib = direction === "before" ? sib.previousElementSibling : sib.nextElementSibling;
    }
    return out;
  }

  // Title, source, column statistics, grouping and totals of one table.
  function tableStructure(tbl) {
    const caption = tbl.querySelector("caption, .gt_heading .gt_title, .gt_title");
    const before = nearbyText(tbl, "before");
    const after = nearbyText(tbl, "after");
    const fig = tbl.closest("figure");
    const figcap = fig && fig.querySelector("figcaption");
    const notes = [
      ...Array.from(tbl.querySelectorAll("tfoot, .gt_sourcenote, .gt_footnote")).map(cellText),
      figcap ? cellText(figcap) : "",
      ...after.slice(0, 1).filter((a) => a.tag === "p" || a.tag === "small" || a.tag === "div").map((a) => a.text),
    ];
    const headerRows = Array.from(tbl.querySelectorAll("thead tr")).filter((r) => !r.querySelector(".gt_title, .gt_subtitle"));
    const headers = headerRows.length ? Array.from(headerRows[headerRows.length - 1].querySelectorAll("th, td")).map(cellText) : [];
    const spanners = headerRows.flatMap((r) => Array.from(r.querySelectorAll("th[colspan], td[colspan]"))).filter((c) => parseInt(c.getAttribute("colspan"), 10) > 1).length;
    const prefixes = {};
    for (const h of headers) {
      const m = h.match(/^(.{2,40}?)(?::| - | – )\s*\S/);
      if (m) prefixes[m[1].toLowerCase()] = (prefixes[m[1].toLowerCase()] || 0) + 1;
    }
    const bodyRows = Array.from(tbl.querySelectorAll("tbody tr"));
    const maxCells = Math.max(0, ...bodyRows.map((r) => r.querySelectorAll(":scope > th, :scope > td").length));
    const isGroupRow = (r) => r.classList.contains("gt_group_heading_row") || r.classList.contains("group") ||
      (r.querySelectorAll(":scope > th, :scope > td").length === 1 && maxCells > 1);
    const groupRows = bodyRows.filter(isGroupRow).length;
    const dataRows = bodyRows.filter((r) => !isGroupRow(r));
    const totalRow = dataRows.find((r) => /^(total|sum|all areas|overall)\b/i.test(cellText(r.querySelector("th, td") || r)));
    const totalRowAlt = tbl.querySelector("tr.gt_grand_summary_row, tr[class*='grand_summary']");
    const totalCandidate = totalRow || totalRowAlt;
    const columns = [];
    for (const row of dataRows) {
      if (row === totalCandidate) continue;
      Array.from(row.querySelectorAll(":scope > th, :scope > td")).forEach((cell, ci) => {
        const col = columns[ci] || (columns[ci] = { texts: [], numeric: 0, blanks: 0, decimals: [], values: [], left_aligned: 0 });
        const t = cellText(cell);
        col.texts.push(t.slice(0, 60));
        if (!t) { col.blanks += 1; return; }
        if (isNumericText(t)) {
          col.numeric += 1;
          const dec = t.includes(".") ? t.split(".").pop().replace(/[^0-9]/g, "").length : 0;
          col.decimals.push(dec);
          col.values.push(parseFloat(t.replace(/[−]/g, "-").replace(/[^0-9.eE+-]/g, "")));
          const align = getComputedStyle(cell).textAlign;
          if (align === "left" || align === "start") col.left_aligned += 1;
        }
      });
    }
    let total = null;
    if (totalCandidate) {
      const ref = dataRows.find((r) => r !== totalCandidate);
      const sig = (r) => {
        const c = r.querySelector("td, th");
        const cs = getComputedStyle(c);
        const rs = getComputedStyle(r);
        return [cs.fontWeight, cs.borderTopWidth, cs.borderTopStyle, rs.borderTopWidth, cs.backgroundColor, rs.backgroundColor].join("|");
      };
      total = { label: cellText(totalCandidate.querySelector("th, td") || totalCandidate).slice(0, 40), set_apart: !ref || sig(ref) !== sig(totalCandidate) };
    }
    return {
      caption: caption ? cellText(caption).slice(0, 200) : null,
      heading_before: (before.find((b) => b.heading || /^h[1-6]$/.test(b.tag) || (b.tag === "p" && /:$/.test(b.text))) || {}).text || null,
      notes: notes.filter(Boolean).map((n) => n.slice(0, 300)),
      header_rows: headerRows.length,
      spanners,
      header_prefix_repeats: Math.max(0, ...Object.values(prefixes)),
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
    const r = el.getBoundingClientRect();
    if (r.right + scrollX <= 0 || r.bottom + scrollY <= 0) continue;
    if (r.width >= 120 && r.height >= 80) viewRects.add([r.left, r.top, r.width, r.height].map(Math.round).join(","));
  }

  return {
    viewport_width: vw,
    viewport_height: vh,
    scroll_width: document.documentElement.scrollWidth,
    scroll_height: document.documentElement.scrollHeight,
    svg_count: document.querySelectorAll("svg").length,
    canvas_count: document.querySelectorAll("canvas").length,
    view_count: viewRects.size,
    table_count: tables.length,
    mark_count: markCount,
    content_area_ratio: contentAreaRatio,
    figures,
    text_items: textItems,
    palette_colors: paletteColors,
    tables,
  };
})()
