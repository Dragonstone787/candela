// Candela control website ("Line & light"): the entry module.
// Plain ES2022 modules without dependencies or a build step; the service serves
// each file as it is. The API contract is docs/develop/api/README.md. Everything degrades
// gracefully against older service builds: endpoints that don't exist yet return
// 404, and the matching menus hide or fall back (device drawings are then
// generated from the zones).
//
// Visual rules: the chrome never takes colours from the LEDs. LED colour only
// appears inside device drawings, previews, effect thumbnails and swatches, and
// LEDs are flat shapes (no glow, no blur, no additive blending).
//
// Modules: lib/ holds pure helpers without the DOM (tested with node --test);
// core.js the DOM helpers, the API, the store and its events, toasts, the router
// and the live connection; ui.js shared controls; shell.js and shell/ the frame
// around the pages (navigation, page header, banners, search); data.js and
// drawings.js what several pages share; editors/ the shared editors; pages/ one
// module per page, loaded the first time the page opens (below).

import './start-key.js';
import {
  $, api, connectLive, fill, h, loadLayout, preloadPage, registerPage, reportError, route, tellLogOfErrors, viewStart,
} from './core.js';
import {
  applyFeatures, applyStatus, followAddress, initCaptureNav, loadProfiles, preloadOnIntent, refreshStatus, startShell,
} from './shell.js';
import { appearance, startAppearance } from './theme/appearance.js';
import { loadFans, loadLcds } from './data.js';
import { hidePrivate } from './kit/secret.js';
import { initNotices } from './notices.js';
import { initAlertNotice } from './alert-notice.js';
import { startAppWindow } from './app-window.js';
import { startScreenWindow } from './screen-window.js';
import { screenRoute } from './lib/screen-window.js';
import { followLanguage, startLanguage } from './language.js';
import { effect } from './base/lit.js';
import { messages } from './lib/i18n.js';

// The start's words (lib/i18n.js).
const t = messages('shell.boot', {
  unreachable: 'Can’t reach the Candela service at {host}. Retrying…',
  profilesFailed: 'Couldn’t load the profiles',
  // What index.html says itself, in English until the words are there.
  skip: 'Skip to content',
  connecting: 'Connecting to Candela…',
  toasts: 'Notifications',
});

/* ═════════════════════════════ Pages ═════════════════════════════ */

// Every page, by the name in its address (docs/develop/website-frame.md, "How pages load"; pages
// under another page's address and old addresses: lib/route.js). A page's
// module loads the first time it opens, or ahead of that (shell.js,
// preloadOnIntent), and sets PAGES.<name> (core.js); test/pages.test.js keeps
// this list and the modules in step. The navigation is shell/pages.js.
registerPage('home', () => import('./pages/home.js'));
registerPage('devices', () => import('./pages/devices.js'));
registerPage('lighting', () => import('./pages/lighting.js'));
registerPage('cooling', () => import('./pages/fans.js'));
registerPage('performance', () => import('./pages/gpu.js'));
registerPage('osd', () => import('./pages/osd.js'));
registerPage('monitor', () => import('./pages/sensors.js'));
registerPage('audio', () => import('./pages/audio.js'));
registerPage('games', () => import('./pages/games.js'));
registerPage('profiles', () => import('./pages/profiles.js'));
registerPage('modules', () => import('./pages/modules.js'));
registerPage('capture', () => import('./pages/capture.js'));
registerPage('keyboard', () => import('./pages/keyboard.js'));
registerPage('gpu-test', () => import('./pages/gpu-test.js'));
registerPage('settings', () => import('./pages/settings.js'));
registerPage('kit', () => import('./pages/kit.js'));

/* ═════════════════════════════ Boot ═════════════════════════════ */

async function waitForService() {
  const boot = $('#boot');
  for (let attempt = 0; ; attempt++) {
    try {
      const s = await api.get('/api/status');
      applyStatus(s);
      return;
    } catch (e) {
      // Not paired yet (another computer), or not signed in (this PC): the pairing
      // dialog asks, or the sign-in page says how, meanwhile.
      if (boot && attempt > 0 && !e?.pairing && !e?.local) {
        boot.classList.add('down');
        fill(boot, h('span', { class: 'boot-dot' }), hidePrivate(h('span', {}, t('unreachable', { host: location.host }))));
      }
      await new Promise((r) => setTimeout(r, Math.min(5000, 1000 + attempt * 500)));
    }
  }
}

async function start() {
  // Whether a file of the start didn't come: index.html then loads the page again, or says so,
  // and nothing here starts.
  const lost = /** @type {Promise<boolean>} */ (/** @type {any} */ (window).candelaStart ?? Promise.resolve(false));
  // A dashboard window's page: only its picture, none of the website.
  const screen = screenRoute(location.hash);
  if (screen !== null) {
    // Its words first (the shell's area, language.js).
    Promise.all([lost, startLanguage()]).then(([gone]) => { if (!gone) startScreenWindow(screen); });
    return;
  }
  // The language first: the page to show loads its words with it (language.js).
  const words = startLanguage();
  // The page to show loads while the service is asked for its status.
  preloadPage(location.hash);
  startAppearance();
  // The language the service's setting names, once it answers (Settings › General).
  effect(() => followLanguage(appearance.value?.language));
  await words;
  if (await lost) return;
  $('.skip').textContent = t('skip');
  $('#toasts').setAttribute('aria-label', t('toasts'));
  $('#boot')?.lastChild?.replaceWith(t('connecting'));
  startShell();
  initNotices();
  initAlertNotice();
  startAppWindow();
  applyFeatures();
  initCaptureNav();
  window.addEventListener('hashchange', (e) => {
    // A dashboard window's page starts afresh, without the website.
    if (screenRoute(location.hash) !== null) location.reload();
    else followAddress(e);
  });
  preloadOnIntent();
  // Past the navigation: to the page's title, so its header's actions and tabs come next.
  $('.skip').addEventListener('click', (e) => {
    e.preventDefault();
    viewStart.focus();
  });
  await waitForService();
  // An error nothing caught goes to the service's log: the window has no console.
  tellLogOfErrors();
  connectLive();
  loadProfiles().catch((e) => reportError(e, t('profilesFailed')));
  loadLayout(true).catch(() => {});
  loadFans().catch(() => {});
  loadLcds().catch(() => {});
  setInterval(() => { if (!document.hidden) refreshStatus(); }, 5000);
  route(false);
}

start();
