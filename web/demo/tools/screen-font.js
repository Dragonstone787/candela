// @ts-check
// Makes web/demo/screen-font.js: the screens' font (Barlow SemiBold, the one the service draws
// screens and the on-screen display with, crates/candela-lcd/assets) cut down to the letters
// the demo's pictures need, as a data address. A picture drawn as SVG can't use a font of the
// page, so each one carries it. Run again when the font changes:
//   node web/demo/tools/screen-font.js
// Needs python3 with fontTools and brotli.

import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = fileURLToPath(new URL('../../../', import.meta.url));
const FONT = join(ROOT, 'crates/candela-lcd/assets/Barlow-SemiBold.ttf');
const OUT = join(ROOT, 'web/demo/screen-font.js');
/** Basic Latin, Latin-1 (accents of the site's languages, °, µ), dashes, quotes, bullet, ellipsis and minus. */
const LETTERS = 'U+0020-007E,U+00A0-00FF,U+2013-2014,U+2018-201E,U+2022,U+2026,U+2212';

const dir = mkdtempSync(join(tmpdir(), 'candela-font-'));
try {
  const cut = join(dir, 'cut.woff2');
  execFileSync('python3', ['-m', 'fontTools.subset', FONT, `--unicodes=${LETTERS}`, '--flavor=woff2', '--layout-features=kern', '--no-hinting', `--output-file=${cut}`], { stdio: 'inherit' });
  const data = readFileSync(cut).toString('base64');
  writeFileSync(OUT, `// @ts-check
// Made by web/demo/tools/screen-font.js: Barlow SemiBold (SIL Open Font License,
// crates/candela-lcd/assets/Barlow-OFL.txt), cut down to the letters the demo's pictures use.

/** The family name the pictures ask for. */
export const SCREEN_FONT = 'Candela Screen';

/** The font as a data address. */
export const SCREEN_FONT_DATA = 'data:font/woff2;base64,${data}';
`);
  console.log(`${OUT}: ${Math.round(data.length / 1000)} kB`);
} finally {
  rmSync(dir, { recursive: true, force: true });
}
