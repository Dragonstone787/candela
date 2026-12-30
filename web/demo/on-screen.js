// @ts-check
// The on-screen display of the demo: over the page, where Candela has it over the whole
// screen and the games on it. It shows what the service says and lets every click through.
// The page's key presses go to the hotkeys.

import { press } from './hotkeys.js';

/** How often it is drawn, in ms, as the display's own usual pace. */
const EVERY = 250;

/** Keeps the display on the page. @param {import('./service.js').DemoService} service */
export function showLayers(service) {
  const over = document.createElement('div');
  over.className = 'demo-osd';
  over.setAttribute('aria-hidden', 'true');
  document.body.append(over);
  /** @type {Map<string, HTMLElement>} */
  const drawn = new Map();
  let busy = false;
  const draw = async () => {
    if (busy || document.hidden) return;
    busy = true;
    try {
      const list = await service.overlays({ width: innerWidth, height: innerHeight });
      for (const [key, el] of drawn) if (!list.some((l) => l.key === key)) { el.remove(); drawn.delete(key); }
      for (const { key, svg, rect, opacity } of list) {
        const el = drawn.get(key) ?? document.createElement('div');
        drawn.set(key, el);
        el.innerHTML = svg;
        Object.assign(el.style, { left: `${rect.x}px`, top: `${rect.y}px`, width: `${rect.width}px`, height: `${rect.height}px`, opacity: String(opacity) });
        over.append(el);
      }
    } finally { busy = false; }
  };
  setInterval(draw, EVERY);
  addEventListener('keydown', (e) => {
    if (e.repeat || !press(service, { code: e.code, ctrl: e.ctrlKey, alt: e.altKey, shift: e.shiftKey, win: e.metaKey })) return;
    e.preventDefault();
    draw();
  });
}
