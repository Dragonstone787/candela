// ESLint for the website (`npm run lint`). The modules run in the browser as they
// are, without a build step; tests and this file run in Node.
import js from '@eslint/js';
import globals from 'globals';

export default [
  // vendor/ holds Lit and Preact Signals as their projects publish them.
  { ignores: ['node_modules/', 'vendor/'] },
  js.configs.recommended,
  {
    files: ['js/**/*.js'],
    languageOptions: { ecmaVersion: 2024, sourceType: 'module', globals: { ...globals.browser } },
    rules: {
      // `const { devices, ...rest } = scene` leaves fields out on purpose.
      'no-unused-vars': ['error', { args: 'none', caughtErrors: 'none', ignoreRestSiblings: true }],
      // The vendored libraries come in through js/base/lit.js only (it leaves out
      // what the content security policy or safe markup rules out).
      'no-restricted-imports': ['error', { patterns: [{ group: ['/vendor/*', '**/vendor/*'], message: 'Import Lit and signals from js/base/lit.js.' }] }],
    },
  },
  {
    files: ['js/base/lit.js'],
    rules: { 'no-restricted-imports': 'off' },
  },
  {
    // The demo's modules run in the browser too, its tools in Node.
    files: ['demo/**/*.js'],
    languageOptions: { ecmaVersion: 2024, sourceType: 'module', globals: { ...globals.browser } },
    rules: { 'no-unused-vars': ['error', { args: 'none', caughtErrors: 'none', ignoreRestSiblings: true }] },
  },
  {
    files: ['demo/tools/**/*.js'],
    languageOptions: { globals: { ...globals.node } },
  },
  {
    files: ['test/**/*.js', 'eslint.config.js'],
    languageOptions: { ecmaVersion: 2024, sourceType: 'module', globals: { ...globals.node } },
  },
  {
    // The browser tests run in Node and send code to a page.
    files: ['test/browser/**/*.js'],
    languageOptions: { globals: { ...globals.node, ...globals.browser } },
  },
];
