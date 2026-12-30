// Bundles the plugin and the Stream Deck SDK into one file, the way Elgato's own
// template does: Stream Deck runs com.candela.sdPlugin/bin/plugin.js with its
// own Node.js (20), and the plugin folder needs nothing else. Next to it go
// Candela's licence and the licences of every package in the bundle.
import commonjs from '@rollup/plugin-commonjs';
import nodeResolve from '@rollup/plugin-node-resolve';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

const folder = 'com.candela.sdPlugin';
/** Licences a bundled package may have. */
const ALLOWED = new Set(['MIT', 'ISC', 'BSD-2-Clause', 'BSD-3-Clause', 'Apache-2.0']);

/** Writes bin/LICENSE.txt (Candela's) and bin/THIRD-PARTY-NOTICES.txt. */
function licences() {
  return {
    name: 'licences',
    generateBundle(_options, bundle) {
      const dirs = new Set();
      for (const file of Object.values(bundle)) {
        if (file.type !== 'chunk') continue;
        for (const id of Object.keys(file.modules)) {
          const m = /^(.*[\\/]node_modules[\\/](?:@[^\\/]+[\\/])?[^\\/]+)[\\/]/.exec(id.replace(/^\0/, ''));
          if (m) dirs.add(m[1]);
        }
      }
      const parts = [...dirs].sort().map((dir) => {
        const pkg = JSON.parse(readFileSync(join(dir, 'package.json'), 'utf8'));
        if (!ALLOWED.has(pkg.license)) this.error(`${pkg.name} is under ${pkg.license}, which isn't one Candela takes`);
        const file = ['LICENSE', 'LICENSE.md', 'LICENSE.txt', 'license'].map((f) => join(dir, f)).find((f) => existsSync(f));
        if (!file) this.error(`${pkg.name} has no licence file`);
        return `${pkg.name} ${pkg.version} (${pkg.license})\n\n${readFileSync(file, 'utf8').trim()}\n`;
      });
      const head = 'plugin.js includes the packages below, under their licences.\n\n';
      this.emitFile({ type: 'asset', fileName: 'THIRD-PARTY-NOTICES.txt', source: head + parts.join(`\n${'-'.repeat(79)}\n\n`) });
      this.emitFile({ type: 'asset', fileName: 'LICENSE.txt', source: readFileSync('../../LICENSE', 'utf8') });
      // bin/plugin.js is an ES module.
      this.emitFile({ type: 'asset', fileName: 'package.json', source: '{ "type": "module" }\n' });
    },
  };
}

export default {
  input: 'src/plugin.js',
  output: {
    file: `${folder}/bin/plugin.js`,
    format: 'es',
    banner: '// Candela for Stream Deck. Licence: LICENSE.txt; bundled packages: THIRD-PARTY-NOTICES.txt.',
  },
  plugins: [nodeResolve({ browser: false, exportConditions: ['node'], preferBuiltins: true }), commonjs(), licences()],
  onwarn(warning, warn) {
    if (warning.code === 'CIRCULAR_DEPENDENCY') return;
    warn(warning);
  },
};
