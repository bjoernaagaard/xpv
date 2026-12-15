// Runs before page scripts.
// 1. Vega UMD: capture every View so canvas-rendered Vega charts can emit an SVG twin.
// 2. Canvas2D + Path2D: record per-canvas draw calls (texts, strokes, fills) so ESM-bundled
//    canvas libraries (uPlot, ECharts) yield full semantic facts without app code changes.
(() => {
  const views = [];
  const patch = (lib) => {
    const View = lib && lib.View;
    if (typeof View?.prototype?.runAsync !== "function") return false;
    if (View.prototype.__xpvPatched) return true;
    const run = View.prototype.runAsync;
    View.prototype.runAsync = function (...args) {
      if (!views.includes(this)) views.push(this);
      return run.apply(this, args);
    };
    View.prototype.__xpvPatched = true;
    return true;
  };
  let ref = window.vega;
  if (ref) patch(ref);
  const vegaDesc = Object.getOwnPropertyDescriptor(window, "vega");
  if ((!vegaDesc || vegaDesc.configurable) && Object.isExtensible(window)) {
    Object.defineProperty(window, "vega", {
      configurable: true,
      enumerable: true,
      get() {
        return ref;
      },
      set(value) {
        ref = value;
        if (!patch(value)) queueMicrotask(() => patch(ref));
      },
    });
  }

  const canvasLogs = new WeakMap();
  const canvasPaths = new WeakMap();
  const path2dRecords = new WeakMap();
  const canvasActivity = { drawAt: 0 };
  const MAX_TEXTS = 600;
  const MAX_STROKES = 2000;
  const MAX_FILLS = 2000;
  const MAX_PTS_PER_PATH = 400;

  Object.defineProperty(window, "__xpvCanvasActivity", {
    value: canvasActivity,
  });

  Object.defineProperty(window, "__xpvProbeHook", {
    value: Object.freeze({ views, canvasLogs, isTransparentColor, matrixRotationDeg }),
  });

  function newPathRec() {
    return { subpaths: [], cur: null, rects: [], arcs: 0, curved: false, totalPts: 0 };
  }

  function clonePathRec(src) {
    const subpaths = src.subpaths.map((sp) => sp.map((p) => [p[0], p[1]]));
    return {
      subpaths,
      cur: subpaths.length ? subpaths[subpaths.length - 1] : null,
      rects: src.rects.map((r) => ({ ...r })),
      arcs: src.arcs,
      curved: src.curved,
      totalPts: src.totalPts,
    };
  }

  function pushPt(rec, x, y, startSubpath) {
    if (!Number.isFinite(x) || !Number.isFinite(y)) return;
    if (startSubpath || !rec.cur) {
      rec.cur = [];
      rec.subpaths.push(rec.cur);
    }
    rec.totalPts += 1;
    if (rec.cur.length < MAX_PTS_PER_PATH) {
      rec.cur.push([x, y]);
    } else {
      // MAX_PTS_PER_PATH bounds dense series, but legend ordering needs the true endpoint.
      rec.cur[rec.cur.length - 1] = [x, y];
    }
  }

  function pushRect(rec, x, y, w, h) {
    if (!Number.isFinite(x) || !Number.isFinite(y) || !Number.isFinite(w) || !Number.isFinite(h)) return;
    const rx = w >= 0 ? x : x + w;
    const ry = h >= 0 ? y : y + h;
    const rw = Math.abs(w);
    const rh = Math.abs(h);
    rec.rects.push({ x: rx, y: ry, width: rw, height: rh });
    pushPt(rec, rx, ry, true);
    pushPt(rec, rx + rw, ry, false);
    pushPt(rec, rx + rw, ry + rh, false);
    pushPt(rec, rx, ry + rh, false);
  }

  function pushArc(rec, x, y, r) {
    if (!Number.isFinite(x) || !Number.isFinite(y) || !Number.isFinite(r)) return;
    rec.arcs += 1;
    const ar = Math.abs(r);
    pushPt(rec, x - ar, y - ar, true);
    pushPt(rec, x + ar, y + ar, false);
  }

  function txPt(m, x, y) {
    return [m.a * x + m.c * y + m.e, m.b * x + m.d * y + m.f];
  }

  function txRect(m, x, y, w, h) {
    const p1 = txPt(m, x, y);
    const p2 = txPt(m, x + w, y);
    const p3 = txPt(m, x + w, y + h);
    const p4 = txPt(m, x, y + h);
    const minX = Math.min(p1[0], p2[0], p3[0], p4[0]);
    const maxX = Math.max(p1[0], p2[0], p3[0], p4[0]);
    const minY = Math.min(p1[1], p2[1], p3[1], p4[1]);
    const maxY = Math.max(p1[1], p2[1], p3[1], p4[1]);
    return { x: minX, y: minY, width: maxX - minX, height: maxY - minY };
  }

  function boundsOfSubpaths(subpaths) {
    let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
    for (const sp of subpaths) {
      for (const p of sp) {
        if (p[0] < minX) minX = p[0];
        if (p[1] < minY) minY = p[1];
        if (p[0] > maxX) maxX = p[0];
        if (p[1] > maxY) maxY = p[1];
      }
    }
    const width = maxX - minX, height = maxY - minY;
    if (![minX, minY, width, height].every(Number.isFinite)) return null;
    return { x: minX, y: minY, width, height };
  }

  function transformPathRec(rec, m) {
    const subpaths = rec.subpaths
      .filter((sp) => sp.length > 0)
      .map((sp) => sp.map((p) => txPt(m, p[0], p[1])));
    const rects = rec.rects.map((r) => txRect(m, r.x, r.y, r.width, r.height));
    return {
      subpaths,
      rects,
      arcs: rec.arcs,
      curved: rec.curved,
      totalPts: rec.totalPts,
      box: boundsOfSubpaths(subpaths),
    };
  }

  function snapshotCtxPath(rec) {
    const subpaths = rec.subpaths
      .filter((sp) => sp.length > 0)
      .map((sp) => sp.slice());
    return {
      subpaths,
      rects: rec.rects.map((r) => ({ ...r })),
      arcs: rec.arcs,
      curved: rec.curved,
      totalPts: rec.totalPts,
      box: boundsOfSubpaths(subpaths),
    };
  }

  function logFor(ctx) {
    const canvas = ctx.canvas;
    let log = canvasLogs.get(canvas);
    if (!log || log.w !== canvas.width || log.h !== canvas.height) {
      log = { w: canvas.width, h: canvas.height, texts: [], strokes: [], fills: [] };
      canvasLogs.set(canvas, log);
    }
    return log;
  }

  function pathFor(ctx) {
    let rec = canvasPaths.get(ctx.canvas);
    if (!rec) {
      rec = newPathRec();
      canvasPaths.set(ctx.canvas, rec);
    }
    return rec;
  }

  function isTransparentColor(color) {
    return !color || color === "transparent" || /(?:^rgba?\((?:[^,]+,){3}|\/)\s*0(?:\.0+)?%?\s*\)$/i.test(color);
  }

  function isVisibleStyle(style, alpha) {
    return typeof style === "string" && alpha > 0 && !isTransparentColor(style);
  }

  function matrixScale(m) {
    return Math.hypot(m.a, m.b) || 1;
  }

  function matrixRotationDeg(m) {
    return Math.abs((Math.atan2(m.b, m.a) * 180) / Math.PI);
  }

  function parseFontPx(font) {
    const m = String(font || "").match(/(\d+(?:\.\d+)?)px/);
    return m ? parseFloat(m[1]) : 12;
  }

  // Observe only successful native calls. Reflect leaves locked prototypes untouched.
  function observeMethod(proto, name, record, marksPaint) {
    const native = proto[name];
    if (typeof native !== "function") return;
    Reflect.set(proto, name, function (...args) {
      const result = native.apply(this, args);
      if (marksPaint) canvasActivity.drawAt = performance.now();
      if (record) record(this, args);
      return result;
    });
  }

  function observeDraw(proto, name, record) {
    observeMethod(proto, name, record, false);
  }

  function observePaint(proto, name, record) {
    observeMethod(proto, name, record, true);
  }

  function installPathRecorder(NativePath) {
    const proto = NativePath.prototype;
    const observePath = (name, record) => observeDraw(proto, name, (path, args) => {
      if (!path2dRecords.has(path)) path2dRecords.set(path, newPathRec());
      record(path2dRecords.get(path), args);
    });
    observePath("moveTo", (rec, [x, y]) => pushPt(rec, x, y, true));
    observePath("lineTo", (rec, [x, y]) => pushPt(rec, x, y, false));
    observePath("bezierCurveTo", (rec, [, , , , x, y]) => { rec.curved = true; pushPt(rec, x, y, false); });
    observePath("quadraticCurveTo", (rec, [, , x, y]) => { rec.curved = true; pushPt(rec, x, y, false); });
    for (const name of ["rect", "roundRect"]) {
      observePath(name, (rec, [x, y, w, h]) => pushRect(rec, x, y, w, h));
    }
    observePath("arc", (rec, [x, y, r]) => pushArc(rec, x, y, r));
    observePath("addPath", (rec, [other]) => {
      const src = path2dRecords.get(other);
      if (!src) return;
      rec.subpaths = rec.subpaths.concat(src.subpaths.map((points) => points.slice()));
      rec.rects = rec.rects.concat(src.rects);
      rec.arcs += src.arcs;
      rec.curved ||= src.curved;
      rec.totalPts += src.totalPts;
      rec.cur = null;
    });
    Reflect.set(window, "Path2D", new Proxy(NativePath, {
      construct(target, args, newTarget) {
        const path = Reflect.construct(target, args, newTarget);
        const src = path2dRecords.get(args[0]);
        if (src) path2dRecords.set(path, clonePathRec(src));
        return path;
      },
    }));
  }

  function resetCanvas(canvas) {
    canvasLogs.delete(canvas);
    canvasPaths.delete(canvas);
  }

  function observeCanvasResize(name) {
    // Even assigning canvas.width to itself clears both the bitmap and the current path.
    const proto = HTMLCanvasElement.prototype;
    const descriptor = Object.getOwnPropertyDescriptor(proto, name);
    if (!descriptor?.set) return;
    Reflect.defineProperty(proto, name, {
      ...descriptor,
      set(value) {
        descriptor.set.call(this, value);
        resetCanvas(this);
      },
    });
  }

  function coversCanvas(ctx, rect) {
    return rect.x <= 0 && rect.y <= 0 &&
      rect.x + rect.width >= ctx.canvas.width && rect.y + rect.height >= ctx.canvas.height;
  }

  function recordFillRect(ctx, [x, y, w, h]) {
    const color = ctx.fillStyle;
    if (!isVisibleStyle(color, ctx.globalAlpha)) return;
    const rect = txRect(ctx.getTransform(), x, y, w, h);
    if (!Number.isFinite(rect.width + rect.height) || rect.width <= 0 || rect.height <= 0) return;
    // Animated charts often repaint an opaque background instead of calling clearRect.
    if (coversCanvas(ctx, rect) && ctx.globalAlpha === 1 && ctx.globalCompositeOperation === "source-over" &&
        !/^rgba\(|\//i.test(color)) {
      canvasLogs.delete(ctx.canvas);
    }
    const log = logFor(ctx);
    if (log.fills.length >= MAX_FILLS) return;
    log.fills.push({ color, alpha: ctx.globalAlpha, isRect: true, rect, box: rect, arcs: 0, curved: false, totalPts: 4 });
  }

  function drawPathSnapshot(ctx, path) {
    const rec = path2dRecords.get(path);
    if (!rec) return snapshotCtxPath(pathFor(ctx));
    const snap = transformPathRec(rec, ctx.getTransform());
    if (snap.box && rec.arcs && !rec.curved && rec.subpaths.every((sp) => sp.length <= 2)) {
      const pairs = snap.subpaths.filter((sp) => sp.length === 2);
      if (pairs.length === rec.arcs) {
        snap.arcPath = path;
        snap.arcBoxes = pairs.map((pair) => boundsOfSubpaths([pair]));
      }
    }
    return snap;
  }

  function recordStroke(ctx, [path]) {
    const log = logFor(ctx);
    if (log.strokes.length >= MAX_STROKES || !isVisibleStyle(ctx.strokeStyle, ctx.globalAlpha)) return;
    const snap = drawPathSnapshot(ctx, path);
    if (!snap.box) return;
    log.strokes.push({
      ...snap,
      color: ctx.strokeStyle,
      lineWidth: ctx.lineWidth * matrixScale(ctx.getTransform()),
      alpha: ctx.globalAlpha,
    });
  }

  function recordFill(ctx, [path]) {
    const log = logFor(ctx);
    if (log.fills.length >= MAX_FILLS || !isVisibleStyle(ctx.fillStyle, ctx.globalAlpha)) return;
    const snap = drawPathSnapshot(ctx, path);
    if (!snap.box) return;
    log.fills.push({
      color: ctx.fillStyle,
      alpha: ctx.globalAlpha,
      isRect: snap.rects.length === 1 && snap.arcs === 0,
      rect: snap.rects.length === 1 ? snap.rects[0] : null,
      box: snap.box,
      arcs: snap.arcs,
      arcPath: snap.arcPath,
      arcBoxes: snap.arcBoxes,
      totalPts: snap.totalPts,
    });
  }

  function recordText(ctx, [rawText, x, y, maxWidth], color) {
    const log = logFor(ctx);
    if (log.texts.length >= MAX_TEXTS || !isVisibleStyle(color, ctx.globalAlpha)) return;
    const text = String(rawText ?? "");
    if (!text.trim() || maxWidth <= 0) return;
    const m = ctx.getTransform();
    const tm = ctx.measureText(text);
    const { actualBoundingBoxLeft: left, actualBoundingBoxRight: right,
      actualBoundingBoxAscent: ascent, actualBoundingBoxDescent: descent } = tm;
    if (![left, right, ascent, descent].every(Number.isFinite)) return;
    const fit = maxWidth < tm.width ? maxWidth / tm.width : 1;
    const rect = txRect(m, x - left * fit, y - ascent, (left + right) * fit, ascent + descent);
    const fontSize = parseFontPx(ctx.font) * matrixScale(m);
    if (![rect.x, rect.y, rect.width, rect.height, fontSize].every(Number.isFinite)) return;
    log.texts.push({ ...rect, text: text.trim().slice(0, 80), fontSize, color, rotationDeg: matrixRotationDeg(m) });
  }

  function installCanvasRecorder(proto) {
    observeCanvasResize("width");
    observeCanvasResize("height");
    observePaint(proto, "reset", (ctx) => resetCanvas(ctx.canvas));
    observePaint(proto, "clearRect", (ctx, [x, y, w, h]) => {
      const rect = txRect(ctx.getTransform(), x, y, w, h);
      if (coversCanvas(ctx, rect)) canvasLogs.delete(ctx.canvas);
    });
    observeDraw(proto, "beginPath", (ctx) => canvasPaths.delete(ctx.canvas));
    for (const [name, offset] of [["moveTo", 0], ["lineTo", 0], ["bezierCurveTo", 4], ["quadraticCurveTo", 2]]) {
      observeDraw(proto, name, (ctx, args) => {
        const rec = pathFor(ctx);
        if (offset > 0) rec.curved = true;
        const [x, y] = txPt(ctx.getTransform(), args[offset], args[offset + 1]);
        pushPt(rec, x, y, name === "moveTo");
      });
    }
    for (const name of ["rect", "roundRect"]) {
      observeDraw(proto, name, (ctx, [x, y, w, h]) => {
        const r = txRect(ctx.getTransform(), x, y, w, h);
        pushRect(pathFor(ctx), r.x, r.y, r.width, r.height);
      });
    }
    observeDraw(proto, "arc", (ctx, [x, y, r]) => {
      const m = ctx.getTransform();
      const [cx, cy] = txPt(m, x, y);
      pushArc(pathFor(ctx), cx, cy, r * matrixScale(m));
    });
    observePaint(proto, "stroke", recordStroke);
    observePaint(proto, "fill", recordFill);
    observePaint(proto, "fillRect", recordFillRect);
    observePaint(proto, "strokeRect", null);
    observePaint(proto, "fillText", (ctx, args) => recordText(ctx, args, ctx.fillStyle));
    observePaint(proto, "strokeText", (ctx, args) => recordText(ctx, args, ctx.strokeStyle));
    observePaint(proto, "drawImage", null);
    observePaint(proto, "putImageData", null);
  }

  if (window.Path2D) installPathRecorder(window.Path2D);
  if (window.CanvasRenderingContext2D) installCanvasRecorder(CanvasRenderingContext2D.prototype);
})();
