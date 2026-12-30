// @ts-check
// Lit's single-file build warns in the console, once, that it is a bundle of all of
// Lit. Candela vendors that build on purpose (no build step, see
// docs/develop/website-kit.md), so the warning is switched off. base/lit.js imports this
// module before the bundle, so it runs first.

/** @type {any} */ (window).litDisableBundleWarning = true;
