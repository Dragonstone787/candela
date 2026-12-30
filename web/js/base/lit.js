// @ts-check
// The website's two libraries, vendored under web/vendor/ (docs/develop/website-kit.md,
// "The two libraries"): Lit 3 for pages and components, @preact/signals-core for the
// state they share. Every module takes them from here, never from vendor/. Like
// every import of the website's, these are relative, so they come from the same
// build as the module that asks (docs/develop/api/README.md, "Website files").

import './quiet.js';
export * from '../../vendor/lit-all.min.js';
export * from '../../vendor/signals-core.js';
