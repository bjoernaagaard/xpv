(() => {
  const vw = window.innerWidth;
  const vh = window.innerHeight;

  function selectorOf(el) {
    if (!el || el.nodeType !== 1) return "document";
    const parts = [];
    let cur = el;
    for (let depth = 0; cur && cur.nodeType === 1 && depth < 4; depth++) {
      let part = cur.tagName.toLowerCase();
      if (cur.id) {
        part += "#" + cur.id;
        parts.unshift(part);
        break;
      }
      if (cur.parentElement) {
        const siblings = Array.from(cur.parentElement.children).filter(
          (c) => c.tagName === cur.tagName
        );
        if (siblings.length > 1) {
          part += `:nth-of-type(${siblings.indexOf(cur) + 1})`;
        }
      }
      parts.unshift(part);
      cur = cur.parentElement;
    }
    return parts.join(" > ");
  }

  function effectiveBg(el) {
    let cur = el;
    while (cur && cur.nodeType === 1) {
      const bg = getComputedStyle(cur).backgroundColor;
      if (bg && bg !== "rgba(0, 0, 0, 0)" && bg !== "transparent") {
        return bg;
      }
      cur = cur.parentElement;
    }
    return "rgb(255, 255, 255)";
  }

  function parseRotationDeg(el) {
    const t = getComputedStyle(el).transform;
    if (t && t !== "none" && t.startsWith("matrix(")) {
      const nums = t
        .slice(7, -1)
        .split(",")
        .map((v) => parseFloat(v.trim()));
      if (nums.length >= 2 && Number.isFinite(nums[0]) && Number.isFinite(nums[1])) {
        const angle = Math.abs((Math.atan2(nums[1], nums[0]) * 180) / Math.PI);
        if (angle > 5) return angle;
      }
    }
    const attr = el.getAttribute && el.getAttribute("transform");
    if (attr) {
      const m = attr.match(/rotate\(\s*(-?\d+(?:\.\d+)?)/);
      if (m) return Math.abs(parseFloat(m[1]));
    }
    return 0;
  }

  const textItems = [];
  const seenTextEls = new Set();

  for (const svgText of document.querySelectorAll("svg text")) {
    const txt = (svgText.textContent || "").trim();
    if (!txt) continue;
    const r = svgText.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) continue;
    const cs = getComputedStyle(svgText);
    const fill = cs.fill && cs.fill !== "none" ? cs.fill : cs.color;
    seenTextEls.add(svgText);
    textItems.push({
      selector: selectorOf(svgText),
      text: txt.slice(0, 80),
      x: r.left,
      y: r.top,
      width: r.width,
      height: r.height,
      font_size_px: parseFloat(cs.fontSize) || 12,
      color: fill || "rgb(0, 0, 0)",
      background: effectiveBg(svgText),
      rotation_deg: parseRotationDeg(svgText),
      is_svg: true,
    });
  }

  const walker = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT);
  let node;
  while ((node = walker.nextNode())) {
    const txt = (node.nodeValue || "").trim();
    if (!txt) continue;
    const el = node.parentElement;
    if (!el || seenTextEls.has(el) || el.closest("svg")) continue;
    const tag = el.tagName.toLowerCase();
    if (tag === "script" || tag === "style" || tag === "noscript") continue;
    const cs = getComputedStyle(el);
    if (cs.display === "none" || cs.visibility === "hidden" || parseFloat(cs.opacity) === 0) continue;
    const r = el.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) continue;
    seenTextEls.add(el);
    textItems.push({
      selector: selectorOf(el),
      text: txt.slice(0, 80),
      x: r.left,
      y: r.top,
      width: r.width,
      height: r.height,
      font_size_px: parseFloat(cs.fontSize) || 12,
      color: cs.color || "rgb(0, 0, 0)",
      background: effectiveBg(el),
      rotation_deg: parseRotationDeg(el),
      is_svg: false,
    });
  }

  const paletteColors = [];
  const seenColors = new Set();
  const markSelectors = "svg rect, svg path, svg circle, svg polygon, svg line, svg ellipse";
  let markCount = 0;
  for (const el of document.querySelectorAll(markSelectors)) {
    const r = el.getBoundingClientRect();
    if (r.width <= 0 && r.height <= 0) continue;
    if (r.width >= vw * 0.92 && r.height >= vh * 0.92) continue;
    markCount += 1;
    const cs = getComputedStyle(el);
    for (const raw of [cs.fill, cs.stroke]) {
      if (!raw || raw === "none" || raw === "transparent" || raw === "rgba(0, 0, 0, 0)") continue;
      if (raw.startsWith("url(")) continue;
      if (!seenColors.has(raw)) {
        seenColors.add(raw);
        paletteColors.push({
          color: raw,
          selector: selectorOf(el),
          area: Math.max(0, r.width * r.height),
        });
      }
    }
  }

  const tables = [];
  for (const tbl of document.querySelectorAll("table")) {
    const tr = tbl.getBoundingClientRect();
    if (tr.width <= 0 || tr.height <= 0) continue;
    const rows = Array.from(tbl.querySelectorAll("tr"));
    let verticalBorders = 0;
    let totalCells = 0;
    let leftAlignedNumbers = 0;
    let totalNumbers = 0;
    let minPad = 999;
    const headers = [];
    const rowBgs = [];

    for (const row of rows) {
      const rcs = getComputedStyle(row);
      const rbg = rcs.backgroundColor;
      if (row.querySelector("td")) rowBgs.push(rbg);
      for (const cell of row.querySelectorAll("th, td")) {
        totalCells += 1;
        const ccs = getComputedStyle(cell);
        const bl = parseFloat(ccs.borderLeftWidth) || 0;
        const br = parseFloat(ccs.borderRightWidth) || 0;
        if (
          (bl > 0 && ccs.borderLeftStyle !== "none") ||
          (br > 0 && ccs.borderRightStyle !== "none")
        ) {
          verticalBorders += 1;
        }
        const pad = Math.min(
          parseFloat(ccs.paddingTop) || 0,
          parseFloat(ccs.paddingBottom) || 0,
          parseFloat(ccs.paddingLeft) || 0,
          parseFloat(ccs.paddingRight) || 0
        );
        if (pad < minPad) minPad = pad;
        const txt = (cell.textContent || "").trim();
        if (cell.tagName.toLowerCase() === "th") {
          headers.push(txt);
        } else if (/^[-+$€£]?\d[\d,.%]*$/.test(txt)) {
          totalNumbers += 1;
          if (ccs.textAlign === "left" || ccs.textAlign === "start") {
            leftAlignedNumbers += 1;
          }
        }
      }
    }

    let alternating = 0;
    for (let i = 1; i < rowBgs.length; i++) {
      if (rowBgs[i] !== rowBgs[i - 1]) alternating += 1;
    }

    tables.push({
      selector: selectorOf(tbl),
      rows: rows.length,
      total_cells: totalCells,
      vertical_border_cells: verticalBorders,
      zebra_striping: rowBgs.length >= 2 && alternating >= Math.floor(rowBgs.length / 2),
      left_aligned_numbers: leftAlignedNumbers,
      total_numbers: totalNumbers,
      min_padding_px: minPad === 999 ? 0 : minPad,
      headers,
    });
  }

  let contentBox = { minX: vw, minY: vh, maxX: 0, maxY: 0 };
  for (const el of document.querySelectorAll("svg, canvas, table, img")) {
    const r = el.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0) continue;
    contentBox.minX = Math.min(contentBox.minX, r.left);
    contentBox.minY = Math.min(contentBox.minY, r.top);
    contentBox.maxX = Math.max(contentBox.maxX, r.right);
    contentBox.maxY = Math.max(contentBox.maxY, r.bottom);
  }
  const contentW = Math.max(0, contentBox.maxX - contentBox.minX);
  const contentH = Math.max(0, contentBox.maxY - contentBox.minY);
  const contentAreaRatio = vw * vh > 0 ? (contentW * contentH) / (vw * vh) : 0;

  return {
    viewport_width: vw,
    viewport_height: vh,
    scroll_width: document.documentElement.scrollWidth,
    scroll_height: document.documentElement.scrollHeight,
    svg_count: document.querySelectorAll("svg").length,
    canvas_count: document.querySelectorAll("canvas").length,
    table_count: tables.length,
    mark_count: markCount,
    content_area_ratio: contentAreaRatio,
    text_items: textItems,
    palette_colors: paletteColors,
    tables,
  };
})()
