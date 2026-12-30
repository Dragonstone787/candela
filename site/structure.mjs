// Reads how Candela is built from the repository itself: the crates, their size and who uses whom.
import fs from 'node:fs';
import path from 'node:path';
import { REPO } from './lib.mjs';

const lines = (dir, ext) => { let n = 0; for (const f of fs.readdirSync(dir, { withFileTypes: true })) { const p = path.join(dir, f.name); if (f.isDirectory()) { if (!['target', 'node_modules', 'vendor'].includes(f.name)) n += lines(p, ext); } else if (f.name.endsWith(ext)) n += fs.readFileSync(p, 'utf8').split('\n').length; } return n; };
// What each part is, in a few words. The longer texts are in pages/dev.mjs.
const ROLE = {
  'candela-core': 'Lighting engine, signals, scenes', 'candela-daemon': 'The service and its HTTP API', 'candela-drivers': 'USB lights, fans and keyboards', 'candela-smbus': 'RAM and graphics card lighting',
  'candela-lcd': 'LCD screens', 'candela-net': 'Lights on the network', 'candela-openrgb': 'OpenRGB servers', 'candela-sensors': 'Temperatures, loads, fan speeds', 'candela-gpu': 'Graphics card tuning', 'candela-gputest': 'Stability test',
  'candela-games': 'Games and adapters', 'candela-chroma': 'Stand-in for Razer Chroma', 'candela-logiled': "Stand-in for Logitech's library", 'candela-lightfx': "Stand-in for Alienware's library", 'candela-audio': 'Sound, volume, the song playing',
  'candela-micfx': 'Audio effects', 'candela-apo': 'Audio plugin for Windows', 'candela-screen': 'Colours of the monitor', 'candela-osd': 'On-screen display', 'candela-kbd': 'Keyboard layouts', 'candela-displays': 'Monitors and their brightness',
  'candela-capture': 'Device capture', 'candela-fakeusb': 'Fake USB devices for tests', 'candela-maker': "Manufacturers' packages",
};
export function crates() {
  return fs.readdirSync(path.join(REPO, 'crates')).filter((n) => fs.existsSync(path.join(REPO, 'crates', n, 'Cargo.toml'))).map((name) => {
    const toml = fs.readFileSync(path.join(REPO, 'crates', name, 'Cargo.toml'), 'utf8');
    const deps = toml.split(/^\[/m).filter((s) => /^(target\..*\.)?dependencies\]/.test(s)).flatMap((s) => [...s.matchAll(/^(candela-[a-z0-9]+)\b/gm)].map((m) => m[1]));
    return { name, role: ROLE[name] || '', lines: lines(path.join(REPO, 'crates', name), '.rs'), deps: [...new Set(deps)].filter((d) => d !== name).sort() };
  }).sort((a, b) => b.lines - a.lines);
}
export const web = () => lines(path.join(REPO, 'web/js'), '.js');
