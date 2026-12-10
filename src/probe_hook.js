// Runs before page scripts.
// 1. Vega UMD: capture every View so canvas-rendered Vega charts can emit an SVG twin.
// 2. Canvas2D + Path2D: record per-canvas draw calls (texts, strokes, fills) so ESM-bundled
//    canvas libraries (uPlot, ECharts) yield full semantic facts without app code changes.
(() => {
  const views = [];
  Object.defineProperty(window, "__xpvVegaViews", { value: views });
  const patch = (lib) => {
    const View = lib && lib.View;
    if (!View || View.prototype.__xpvPatched) return Boolean(View);
    const run = View.prototype.runAsync;
    View.prototype.runAsync = function (...args) {
      if (!views.includes(this)) views.push(this);
      return run.apply(this, args);
    };
    View.prototype.__xpvPatched = true;
    return true;
  };
  let ref;
  try {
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
  } catch (_) {
    /* page already defines vega */
  }

  // ---------- Canvas2D + Path2D draw-call recorder ----------

  const canvasLogs = new WeakMap();
  const ctxPaths = new WeakMap();
  const path2dRecords = new WeakMap();
  const MAX_TEXTS = 600;
  const MAX_STROKES = 2000;
  const MAX_FILLS = 2000;
  const MAX_PTS_PER_PATH = 400;

  Object.defineProperty(window, "__xpvCanvasLogs", { value: canvasLogs });

  function newPathRec() {
    return { subpaths: [], cur: null, rects: [], arcs: 0, curved: false, totalPts: 0 };
  }

  function clonePathRec(src) {
    if (!src) return newPathRec();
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
      // Keep the final point exact even when a dense series exceeds the cap.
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
    return Number.isFinite(minX)
      ? { x: minX, y: minY, width: maxX - minX, height: maxY - minY }
      : null;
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
    const canvas = ctx && ctx.canvas;
    if (!canvas) return null;
    let log = canvasLogs.get(canvas);
    if (!log || log.w !== canvas.width || log.h !== canvas.height) {
      log = { w: canvas.width, h: canvas.height, texts: [], strokes: [], fills: [] };
      canvasLogs.set(canvas, log);
    }
    return log;
  }

  function pathFor(ctx) {
    let rec = ctxPaths.get(ctx);
    if (!rec) {
      rec = newPathRec();
      ctxPaths.set(ctx, rec);
    }
    return rec;
  }

  function isVisibleStyle(style, alpha) {
    if (typeof style !== "string" || !style || alpha <= 0) return false;
    if (style === "transparent" || style === "rgba(0, 0, 0, 0)") return false;
    if (/rgba\([^)]*,\s*0(?:\.0+)?\s*\)$/.test(style)) return false;
    return true;
  }

  function matrixScale(m) {
    return Math.hypot(m.a, m.b) || 1;
  }

  function matrixRotationDeg(m) {
    const deg = Math.abs((Math.atan2(m.b, m.a) * 180) / Math.PI);
    return deg > 180 ? 360 - deg : deg;
  }

  function parseFontPx(font) {
    const m = String(font || "").match(/(\d+(?:\.\d+)?)px/);
    return m ? parseFloat(m[1]) : 12;
  }

  // Patch Path2D so uPlot (and other Path2D users) record paths cleanly.
  try {
    const OrigPath2D = window.Path2D;
    if (typeof OrigPath2D === "function") {
      const pProto = OrigPath2D.prototype;
      const getP = (p) => {
        let rec = path2dRecords.get(p);
        if (!rec) {
          rec = newPathRec();
          path2dRecords.set(p, rec);
        }
        return rec;
      };
      const wrapP = (name, fn) => {
        const orig = pProto[name];
        if (typeof orig !== "function") return;
        pProto[name] = function (...args) {
          try { fn(getP(this), args); } catch (_) { /* ignore */ }
          return orig.apply(this, args);
        };
      };
      wrapP("moveTo", (rec, [x, y]) => pushPt(rec, x, y, true));
      wrapP("lineTo", (rec, [x, y]) => pushPt(rec, x, y, false));
      wrapP("bezierCurveTo", (rec, [, , , , x, y]) => { rec.curved = true; pushPt(rec, x, y, false); });
      wrapP("quadraticCurveTo", (rec, [, , x, y]) => { rec.curved = true; pushPt(rec, x, y, false); });
      wrapP("rect", (rec, [x, y, w, h]) => pushRect(rec, x, y, w, h));
      wrapP("roundRect", (rec, [x, y, w, h]) => pushRect(rec, x, y, w, h));
      wrapP("arc", (rec, [x, y, r]) => pushArc(rec, x, y, r));
      wrapP("addPath", (rec, [other]) => {
        const src = other && path2dRecords.get(other);
        if (!src) return;
        for (const sp of src.subpaths) rec.subpaths.push(sp.map((p) => [p[0], p[1]]));
        for (const r of src.rects) rec.rects.push({ ...r });
        rec.arcs += src.arcs;
        rec.curved = rec.curved || src.curved;
        rec.totalPts += src.totalPts;
        rec.cur = null;
      });
      const WrappedPath2D = function Path2D(...args) {
        const inst = new OrigPath2D(...args);
        if (args.length === 1 && args[0] instanceof OrigPath2D) {
          path2dRecords.set(inst, clonePathRec(path2dRecords.get(args[0])));
        }
        return inst;
      };
      WrappedPath2D.prototype = pProto;
      Object.setPrototypeOf(WrappedPath2D, OrigPath2D);
      window.Path2D = WrappedPath2D;
    }
  } catch (_) {
    /* Path2D unavailable or non-configurable */
  }

  // Patch CanvasRenderingContext2D.prototype.
  try {
    const proto = window.CanvasRenderingContext2D && window.CanvasRenderingContext2D.prototype;
    if (proto) {
      const origClearRect = proto.clearRect;
      proto.clearRect = function (x, y, w, h) {
        try {
          const log = logFor(this);
          if (log && this.canvas.width > 0 && this.canvas.height > 0) {
            const r = txRect(this.getTransform(), x, y, w, h);
            if (r.width * r.height >= this.canvas.width * this.canvas.height * 0.85) {
              log.texts.length = 0;
              log.strokes.length = 0;
              log.fills.length = 0;
            }
          }
        } catch (_) { /* ignore */ }
        return origClearRect.call(this, x, y, w, h);
      };

      const origBeginPath = proto.beginPath;
      proto.beginPath = function () {
        ctxPaths.set(this, newPathRec());
        return origBeginPath.call(this);
      };

      const wrapMove = (name, startSubpath, isCurve) => {
        const orig = proto[name];
        if (typeof orig !== "function") return;
        proto[name] = function (...args) {
          try {
            const rec = pathFor(this);
            if (isCurve) rec.curved = true;
            const len = args.length;
            const pt = txPt(this.getTransform(), args[len - 2], args[len - 1]);
            pushPt(rec, pt[0], pt[1], startSubpath);
          } catch (_) { /* ignore */ }
          return orig.apply(this, args);
        };
      };
      wrapMove("moveTo", true, false);
      wrapMove("lineTo", false, false);
      wrapMove("bezierCurveTo", false, true);
      wrapMove("quadraticCurveTo", false, true);

      for (const rectName of ["rect", "roundRect"]) {
        const orig = proto[rectName];
        if (typeof orig !== "function") continue;
        proto[rectName] = function (x, y, w, h, ...rest) {
          try {
            const r = txRect(this.getTransform(), x, y, w, h);
            pushRect(pathFor(this), r.x, r.y, r.width, r.height);
          } catch (_) { /* ignore */ }
          return orig.call(this, x, y, w, h, ...rest);
        };
      }

      const origArc = proto.arc;
      proto.arc = function (x, y, r, ...rest) {
        try {
          const m = this.getTransform();
          const c = txPt(m, x, y);
          pushArc(pathFor(this), c[0], c[1], r * matrixScale(m));
        } catch (_) { /* ignore */ }
        return origArc.call(this, x, y, r, ...rest);
      };

      const origStroke = proto.stroke;
      proto.stroke = function (...args) {
        try {
          const log = logFor(this);
          if (log && log.strokes.length < MAX_STROKES && this.lineWidth > 0 && isVisibleStyle(this.strokeStyle, this.globalAlpha)) {
            const m = this.getTransform();
            const isP2d = args.length > 0 && args[0] && path2dRecords.has(args[0]);
            const snap = isP2d
              ? transformPathRec(path2dRecords.get(args[0]), m)
              : snapshotCtxPath(pathFor(this));
            if (snap.subpaths.length) {
              log.strokes.push({
                color: this.strokeStyle,
                lineWidth: this.lineWidth * matrixScale(m),
                dash: typeof this.getLineDash === "function" ? this.getLineDash() : [],
                alpha: this.globalAlpha,
                curved: snap.curved,
                totalPts: snap.totalPts,
                subpaths: snap.subpaths,
                rects: snap.rects,
                arcs: snap.arcs,
                box: snap.box,
              });
            }
          }
        } catch (_) { /* ignore */ }
        return origStroke.apply(this, args);
      };

      const origFill = proto.fill;
      proto.fill = function (...args) {
        try {
          const log = logFor(this);
          if (log && log.fills.length < MAX_FILLS && isVisibleStyle(this.fillStyle, this.globalAlpha)) {
            const m = this.getTransform();
            const isP2d = args.length > 0 && args[0] && path2dRecords.has(args[0]);
            const snap = isP2d
              ? transformPathRec(path2dRecords.get(args[0]), m)
              : snapshotCtxPath(pathFor(this));
            if (snap.box) {
              log.fills.push({
                color: this.fillStyle,
                alpha: this.globalAlpha,
                isRect: snap.rects.length === 1 && snap.arcs === 0,
                rect: snap.rects.length === 1 ? snap.rects[0] : null,
                box: snap.box,
                arcs: snap.arcs,
                curved: snap.curved,
                totalPts: snap.totalPts,
              });
            }
          }
        } catch (_) { /* ignore */ }
        return origFill.apply(this, args);
      };

      const origFillRect = proto.fillRect;
      proto.fillRect = function (x, y, w, h) {
        try {
          const log = logFor(this);
          if (log && log.fills.length < MAX_FILLS && isVisibleStyle(this.fillStyle, this.globalAlpha)) {
            const r = txRect(this.getTransform(), x, y, w, h);
            if (r.width > 0 && r.height > 0) {
              log.fills.push({
                color: this.fillStyle,
                alpha: this.globalAlpha,
                isRect: true,
                rect: r,
                box: r,
                arcs: 0,
                curved: false,
                totalPts: 4,
              });
            }
          }
        } catch (_) { /* ignore */ }
        return origFillRect.call(this, x, y, w, h);
      };

      const recordText = (ctx, rawText, x, y, style) => {
        const text = String(rawText ?? "").trim();
        if (!text) return;
        const log = logFor(ctx);
        if (!log || log.texts.length >= MAX_TEXTS || !isVisibleStyle(style, ctx.globalAlpha)) return;
        const m = ctx.getTransform();
        const scale = matrixScale(m);
        const rot = matrixRotationDeg(m);
        const fontSize = parseFontPx(ctx.font) * scale;
        const tm = ctx.measureText(text);
        const tw = Math.max(tm.width * scale, fontSize * 0.5);
        const th = fontSize * 1.15;
        const anchor = txPt(m, x, y);
        const align = ctx.textAlign || "start";
        const base = ctx.textBaseline || "alphabetic";
        let lx = 0;
        if (align === "center") lx = -tw / 2;
        else if (align === "right" || align === "end") lx = -tw;
        let ly = -th * 0.8;
        if (base === "top" || base === "hanging") ly = 0;
        else if (base === "middle") ly = -th / 2;
        else if (base === "bottom" || base === "ideographic") ly = -th;
        const rad = Math.atan2(m.b, m.a);
        const cos = Math.cos(rad);
        const sin = Math.sin(rad);
        const corners = [
          [lx, ly],
          [lx + tw, ly],
          [lx + tw, ly + th],
          [lx, ly + th],
        ].map(([dx, dy]) => [anchor[0] + dx * cos - dy * sin, anchor[1] + dx * sin + dy * cos]);
        const minX = Math.min(...corners.map((c) => c[0]));
        const maxX = Math.max(...corners.map((c) => c[0]));
        const minY = Math.min(...corners.map((c) => c[1]));
        const maxY = Math.max(...corners.map((c) => c[1]));
        log.texts.push({
          text: text.slice(0, 80),
          x: minX,
          y: minY,
          width: maxX - minX,
          height: maxY - minY,
          fontSize,
          color: style,
          rotationDeg: rot,
        });
      };

      const origFillText = proto.fillText;
      proto.fillText = function (text, x, y, ...rest) {
        try { recordText(this, text, x, y, this.fillStyle); } catch (_) { /* ignore */ }
        return origFillText.call(this, text, x, y, ...rest);
      };

      const origStrokeText = proto.strokeText;
      proto.strokeText = function (text, x, y, ...rest) {
        try { recordText(this, text, x, y, this.strokeStyle); } catch (_) { /* ignore */ }
        return origStrokeText.call(this, text, x, y, ...rest);
      };
    }
  } catch (_) {
    /* Canvas2D unavailable */
  }
})();
