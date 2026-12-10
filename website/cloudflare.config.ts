export default {
  worker: {
    name: "xpv-docs",
    compatibilityDate: "2026-12-04",
    domains: ["xpv.dynd.ai"],
    workersDev: false,
    previewUrls: true,
    assets: {
      htmlHandling: "auto-trailing-slash",
      notFoundHandling: "404-page",
    },
  },
};
