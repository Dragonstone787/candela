// A dashboard window's page (`#/screen/<id>`): only the screen's picture, filling
// the window, for a monitor by the PC; double-click or F11 makes it full screen.
// (On Windows the Candela app has windows of its own for this, with the same
// pictures, rhythm and words: app/candela-app/src/feed.rs.) It fetches the picture
// at the screen's frame rate, which is what keeps the service drawing it; a hidden
// page fetches nothing, so the service rests.

import { deviceHref, h } from './core.js';
import { fetchEvery } from './lib/screen-window.js';
import { LivePicture } from './live-picture.js';
import { backoff, enc, num } from './lib/util.js';
import { messages } from './lib/i18n.js';

// A dashboard window's words (lib/i18n.js).
const t = messages('shell.screenWindow', {
  fullScreen: 'Double-click for full screen.',
  open: 'Open Candela',
  off: 'Nothing to show: this screen is turned off, or has no dashboard.',
  gone: 'This dashboard window isn’t there any more. Add one again in Candela, on the Devices page.',
  notPaired: 'This computer isn’t paired with Candela yet. Open Candela’s website in this browser once and enter the pairing code.',
  notSignedIn: 'This browser isn’t signed in to Candela on this PC. Open Candela from its icon in the notification area, or run “candela open”.',
  answered: 'Candela answered HTTP {status}. Trying again…',
  waiting: 'Waiting for Candela…',
});

/** The screen's settings (frame rate, name) are read again this often, in ms. */
const SETTINGS_EVERY = 15000;
/** The pointer and the hint hide after this long without a move, in ms. */
const IDLE_MS = 2500;

/**
 * Shows dashboard window `id` in place of the website.
 * @param {string} id
 */
export function startScreenWindow(id) {
  const root = document.documentElement;
  root.classList.add('screen-window');
  const pic = new LivePicture({ class: 'sw-pic' });
  const note = h('p', { class: 'sw-note', role: 'status', hidden: true });
  // Candela opens on the window's own page in Devices, where its dashboard is chosen.
  const hint = h('div', { class: 'sw-hint' },
    h('span', {}, t('fullScreen')),
    h('a', { href: `/${deviceHref(id, 'screen')}` }, t('open')));
  const main = h('main', { class: 'sw' }, pic.el, note, hint);
  document.body.append(main);

  let fps = 10;
  /** @type {string | null} */
  let etag = null;
  let fails = 0;
  // A fetch is under way or due (none while the page is hidden).
  let pending = false;

  /** @param {string} text */
  const say = (text) => {
    note.textContent = text;
    note.hidden = !text;
  };

  function clear() {
    pic.clear();
    etag = null;
  }

  /** @param {number} ms */
  function schedule(ms) {
    pending = true;
    setTimeout(frame, ms);
  }

  async function frame() {
    if (document.hidden) { pending = false; return; }
    let wait = fetchEvery(fps);
    try {
      const res = await fetch(`/api/lcds/${enc(id)}/preview`, { cache: 'no-store', headers: etag ? { 'If-None-Match': etag } : {} });
      fails = 0;
      if (res.status === 200) {
        // One that can't be shown is fetched again.
        etag = await pic.show(await res.blob()) ? res.headers.get('ETag') : null;
        say('');
      } else if (res.status === 304) {
        say('');
      } else if (res.status === 204) {
        clear();
        say(t('off'));
      } else if (res.status === 404) {
        clear();
        say(t('gone'));
        wait = 5000;
      } else if (res.status === 401) {
        clear();
        // This PC without the local token (`local`), or another computer unpaired.
        const local = await res.json().then((b) => b?.local === true, () => false);
        say(local ? t('notSignedIn') : t('notPaired'));
        wait = 5000;
      } else {
        say(t('answered', { status: res.status }));
        wait = 5000;
      }
    } catch {
      // The service restarts (an update) or stopped: the last picture stays.
      fails += 1;
      say(t('waiting'));
      wait = backoff(fails - 1, 1000, 10000);
    }
    schedule(wait);
  }

  async function readSettings() {
    if (document.hidden) return;
    try {
      const res = await fetch(`/api/lcds/${enc(id)}`, { cache: 'no-store' });
      if (!res.ok) return;
      const l = await res.json();
      fps = num(l?.settings?.fps, num(l?.capabilities?.live?.default_fps, 10));
      if (typeof l?.name === 'string') {
        document.title = `${l.name} – Candela`;
        pic.label = l.name;
      }
    } catch { /* the picture's fetches say what is wrong */ }
  }

  document.addEventListener('visibilitychange', () => {
    if (!document.hidden && !pending) {
      readSettings();
      schedule(0);
    }
  });
  // Another address shows the website (or another window): start afresh.
  window.addEventListener('hashchange', () => location.reload());

  // The pointer hides over the picture; the hint shows while it moves.
  let idle = 0;
  const wake = () => {
    root.classList.remove('sw-idle');
    clearTimeout(idle);
    idle = window.setTimeout(() => root.classList.add('sw-idle'), IDLE_MS);
  };
  window.addEventListener('pointermove', wake);
  wake();
  main.addEventListener('dblclick', () => {
    if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
    else root.requestFullscreen?.().catch(() => {});
  });

  readSettings();
  setInterval(readSettings, SETTINGS_EVERY);
  schedule(0);
}
