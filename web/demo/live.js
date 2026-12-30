// @ts-check
// The demo's live connection (docs/develop/api/README.md, "Live updates"): what the website opens
// as a WebSocket, answered here. LED colours about 30 times a second unless a page wants
// none, the canvas picture 15 times while one asks for it, the readings and the profile
// once a second.

/** @typedef {import('./service.js').DemoService} DemoService */

const FRAME_MS = 33;
/** The canvas picture's cells along its longer side. */
const CELLS = 96;

/** The colours of the LEDs as a message. @param {number} gen  The layout's. @param {Uint8Array} rgb */
export function frameMessage(gen, rgb) {
  const m = new Uint8Array(5 + rgb.length);
  m[0] = 1;
  new DataView(m.buffer).setUint32(1, gen, true);
  m.set(rgb, 5);
  return m.buffer;
}

/** How many columns and rows a picture of a part of the canvas has. @param {number[]} view @param {number[]} canvas  Its width and height. @returns {[number, number]} */
export function gridOf([l, t, r, b], [width, height]) {
  const w = (r - l) * width, h = (b - t) * height, cell = Math.max(w, h) / CELLS;
  return [Math.max(1, Math.round(w / cell)), Math.max(1, Math.round(h / cell))];
}

/** A picture of the canvas as a message. @param {number[]} view @param {number} cols @param {number} rows @param {Uint8Array} rgb */
export function pictureMessage(view, cols, rows, rgb) {
  const m = new Uint8Array(21 + rgb.length), d = new DataView(m.buffer);
  m[0] = 2;
  d.setUint16(1, cols, true);
  d.setUint16(3, rows, true);
  view.forEach((v, i) => d.setFloat32(5 + 4 * i, v, true));
  m.set(rgb, 21);
  return m.buffer;
}

/** The part of the canvas a page asks for, kept inside it; the whole canvas without one. @param {unknown} v @returns {[number, number, number, number]} */
export function viewOf(v) {
  if (!Array.isArray(v) || v.length !== 4) return [0, 0, 1, 1];
  const [l, t, r, b] = v.map((x) => Math.min(1, Math.max(0, Number(x) || 0)));
  return r > l && b > t ? [l, t, r, b] : [0, 0, 1, 1];
}

/** Stands in for a WebSocket to the service. */
export class DemoSocket extends EventTarget {
  static CONNECTING = 0;
  static OPEN = 1;
  static CLOSING = 2;
  static CLOSED = 3;

  /** @param {Promise<DemoService>} service */
  constructor(service) {
    super();
    this.readyState = DemoSocket.CONNECTING;
    this.binaryType = 'arraybuffer';
    /** The part of the canvas a page shows, if it asked for its picture. @type {[number, number, number, number] | null} */
    this.view = null;
    /** Whether the page takes the LEDs' colours: until it says no. */
    this.leds = true;
    this.timer = 0;
    service.then((s) => s.ready.then(() => this.open(s)), () => this.close());
  }

  /** @param {DemoService} service */
  open(service) {
    if (this.readyState !== DemoSocket.CONNECTING) return;
    this.service = service;
    this.readyState = DemoSocket.OPEN;
    this.dispatchEvent(new Event('open'));
    const { gen, canvas } = service.recorded['/api/layout'].is;
    let last = performance.now(), second = -Infinity, pictured = -Infinity;
    const status = async () => {
      const now = performance.now(), dt = Math.min(5, (now - second) / 1000);
      second = now;
      this.say(await service.live(dt));
    };
    const tick = () => {
      const now = performance.now(), lights = service.lights;
      // A tab in the background is slowed down: the lights don't jump when it is back.
      lights.step(Math.min(0.25, (now - last) / 1000), service.readings.signals(service.now()));
      last = now;
      if (this.leds) this.give(frameMessage(gen, lights.frame()));
      if (this.view && now - pictured > 60) {
        pictured = now;
        const [cols, rows] = gridOf(this.view, canvas);
        this.give(pictureMessage(this.view, cols, rows, lights.picture(this.view, cols, rows)));
      }
      if (now - second >= 1000) status();
    };
    service.tell = (message) => { if (message) this.say(message); else status(); };
    this.timer = Number(setInterval(tick, FRAME_MS));
    tick();
  }

  /** @param {any} message */
  say(message) { this.give(JSON.stringify(message)); }

  /** @param {string | ArrayBuffer} data */
  give(data) { if (this.readyState === DemoSocket.OPEN) this.dispatchEvent(new MessageEvent('message', { data })); }

  /** What the page says. @param {unknown} text */
  send(text) {
    const m = JSON.parse(String(text));
    if (m.type === 'canvas') this.view = m.on ? viewOf(m.view) : null;
    if (m.type === 'leds') this.leds = m.on;
  }

  close() {
    if (this.readyState === DemoSocket.CLOSED) return;
    clearInterval(this.timer);
    this.readyState = DemoSocket.CLOSED;
    if (this.service) this.service.tell = null;
    // As a real one does: after the caller is done.
    queueMicrotask(() => this.dispatchEvent(new Event('close')));
  }
}
