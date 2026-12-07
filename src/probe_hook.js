// Runs before page scripts. Vega's UMD build assigns `window.vega` and fills it in the
// same script, so patch `View` right after that assignment settles.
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
})();
