// @ts-check
// The demo's entry (docs/develop/fake-devices.md, "The demo on the website"): the built page loads it before
// js/main.js. It puts the demo's service (service.js) behind `fetch('/api/…')` and the
// live connection, so the website runs as it is, and adds the bar (bar.js). Only
// tools/build.js puts it into a page; Candela itself carries nothing of it.

import { LANGUAGES } from '../js/lib/i18n.js';
import { showBar } from './bar.js';
import { holdWrites } from './hold.js';
import { DemoSocket } from './live.js';
import { showMaker } from './maker.js';
import { showLayers } from './on-screen.js';
import { DemoService } from './service.js';
import { KEY } from './state.js';
import { words } from './words.js';

const file = globalThis.fetch.bind(globalThis);
/** @param {string} name */
const recorded = (name) => file(new URL(`./data/${name}`, import.meta.url)).then((r) => (r.ok ? r : Promise.reject(new Error(`${name}: ${r.status}`))));

/** This browser's storage, or null where it is refused. */
const storage = (() => { try { return globalThis.localStorage; } catch { return null; } })();
const notHere = () => words().notHere;

// The page around the demo, or a link to it, says once which language it is in (`?lang=de`). The address
// goes on saying it until the storage has it (hold.js), so that a reload opens in it again.
const wanted = new URLSearchParams(location.search).get('lang'), asked = LANGUAGES.find((l) => l.id === wanted)?.id ?? null;
const tidy = () => { if (wanted !== null) history.replaceState(history.state, '', location.pathname + location.hash); };
if (storage) holdWrites(storage, { kept: tidy });
if (asked) {
  try { storage?.setItem('candela.language', asked); } catch { /* refused: the browser's language */ }
} else tidy();

const service = recorded('api.json').then((r) => r.text())
  .then((api) => new DemoService({ language: asked, api, load: (name) => recorded(name).then((r) => r.json()), storage, notHere, saved: () => changed?.() }));
service.catch((e) => console.error('The demo couldn’t load:', e));

/** The website's request to the service, answered here. @param {string} address @param {RequestInit} init */
async function answered(address, init) {
  const { signal, body } = init, stopped = () => { if (signal?.aborted) throw signal.reason ?? new DOMException('Aborted', 'AbortError'); };
  stopped();
  let sent;
  try { sent = typeof body === 'string' ? JSON.parse(body) : undefined; } catch { sent = undefined; }
  // A file (a pack to read): its text.
  if (body instanceof Blob) sent = { file: await body.text() };
  const a = await (await service).answer((init.method ?? 'GET').toUpperCase(), address, sent);
  stopped();
  const headers = new Headers({ 'Content-Type': a.type ?? 'application/json', ...a.headers }), etag = headers.get('ETag');
  if (etag && new Headers(init.headers).get('If-None-Match') === etag) return new Response(null, { status: 304, headers });
  if (a.refused) setTimeout(sayNotHere, 300);
  return new Response(a.type ? a.body : JSON.stringify(a.body), { status: a.status, headers });
}

globalThis.fetch = async (input, init = {}) => {
  const url = new URL(input instanceof Request ? input.url : String(input), location.href);
  if (url.origin !== location.origin || !url.pathname.startsWith('/api/')) return file(input, init);
  return answered(url.pathname + url.search, init);
};

globalThis.WebSocket = /** @type {any} */ (class extends DemoSocket {
  constructor() { super(service); }
});

/** Says that something isn't in the demo, unless the page already does. */
async function sayNotHere() {
  const text = notHere();
  if (document.body.innerText.includes(text)) return;
  const { toast } = await import('../js/kit/toast.js');
  toast(text);
}

// The service's live pictures are SVGs here, which createImageBitmap doesn't take: through an image.
const bitmap = globalThis.createImageBitmap?.bind(globalThis);
globalThis.createImageBitmap = /** @type {any} */ (async (/** @type {any} */ from, /** @type {any[]} */ ...how) => {
  if (!(from instanceof Blob) || !from.type.startsWith('image/svg')) return bitmap(from, .../** @type {[any]} */ (how));
  const image = new Image(), address = URL.createObjectURL(from);
  try {
    image.src = address;
    await image.decode();
    return await bitmap(image, .../** @type {[any]} */ (how));
  } finally { URL.revokeObjectURL(address); }
});

// Files to save come from an address of the service: a link's click, not a fetch.
/** @param {HTMLAnchorElement | null | undefined} a */
const ofService = (a) => a?.getAttribute('href')?.startsWith('/api/');
document.addEventListener('click', (e) => {
  if (!ofService(e.target instanceof Element ? e.target.closest('a') : null)) return;
  e.preventDefault();
  sayNotHere();
}, true);
const click = HTMLAnchorElement.prototype.click;
HTMLAnchorElement.prototype.click = function () {
  if (!ofService(this)) return click.call(this);
  // A capture's file goes with the issue the page opens next (maker.js): only without one it isn't here.
  setTimeout(() => { if (!document.querySelector('.demo-issue')) sayNotHere(); });
};

const changed = showBar();
service.then((s) => { showLayers(s); showMaker(s); }, () => {});
try { if (storage?.getItem(KEY)) changed(); } catch { /* nothing kept */ }

/** For the tests: what was asked that nothing answers. */
Object.assign(globalThis, { candelaDemo: service });
