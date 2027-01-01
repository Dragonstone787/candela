// The frame around the pages, for the pages and main.js: the service status
// and profiles, the address bar (unsaved work), a new service version, updates,
// and what only the PC Candela runs on may do. The frame's parts are in
// shell/ (app.js: navigation, header, banners; now.js: the Now block; search.js:
// search); the theme is js/theme/appearance.js.

import { clamp, enc, isObj } from './lib/util.js';
import { formatList, messages } from './lib/i18n.js';
import { isRoute } from './lib/route.js';
import { versionStep } from './lib/version.js';
import { autoUntil } from './lib/schedule.js';
import {
  api, emit, h, live, liveUnanswered, loadLayout, loadPageOf, on, preloadPage, reportError,
  route, routedHash, store, toast, unsavedWork, viewKey,
} from './core.js';
import { unanswered } from './lib/api.js';
import { confirmDialog } from './ui.js';
import { installRequested, offerWhatsNew, updateBanner } from './updates.js';
import { setBanner } from './shell/banners.js';
import { settingBrightness, showBrightness } from './shell/now-state.js';
import { extraPages } from './shell/pages.js';
import { navExtras, packagesReady, updateReady } from './shell/state.js';

// The frame's words (lib/i18n.js): leaving unsaved work, a new service version, profile switches.
const t = messages('shell.frame', {
  unsaved: 'Not saved yet: {what}.',
  leaveTitle: 'Leave without saving?',
  leave: 'Leave',
  stay: 'Stay',
  versionTitle: 'Candela {version} is running',
  versionText: 'This page still runs the website of version {old}, so it may not work right. Reload it to use the new version.',
  reloadNow: 'Reload now',
  later: 'Later',
  versionToast: 'Candela {version} is running: this page reloads once your changes are saved.',
  switched: 'Switched to {name}',
  switchedAuto: 'Switched to {name}. Your choice wins until {until}.',
  switchFailed: 'Couldn’t switch to {name}',
});

export { startShell } from './shell/app.js';

/**
 * The Now block's brightness, for pages that change it (Settings): the block
 * itself is shell/now.js, its state shell/now-state.js.
 */
export const nowBlock = {
  /** The brightness was set elsewhere: the Now block shows it. @param {number} v */
  setBrightness(v) { showBrightness(clamp(Number(v), 0, 1)); },
};

export function applyStatus(s) {
  if (!isObj(s)) return;
  const prevGen = store.status?.layout_gen;
  // The brightness the user just set wins over an older status.
  const keepB = settingBrightness() && store.status ? store.status.brightness : undefined;
  store.status = s;
  if (keepB !== undefined) store.status.brightness = keepB;
  store.statusAt = Date.now();
  if (live.state !== 'live') {
    if (typeof s.fps === 'number') store.stats.fps = s.fps;
    if (typeof s.fps_limit === 'number') store.stats.fps_limit = s.fps_limit;
    if (typeof s.render_ms === 'number') store.stats.render_ms = s.render_ms;
  }
  if (typeof s.leds === 'number') store.stats.leds = s.leds;
  if (typeof s.devices === 'number') store.stats.devices = s.devices;
  emit('stats', store.stats);
  if (typeof s.brightness === 'number') showBrightness(store.status.brightness);
  checkVersion(s.version);
  if (s.active_profile && s.active_profile !== store.profile.active) loadProfiles().catch(() => {});
  if (prevGen !== undefined && s.layout_gen !== prevGen && live.state !== 'live') loadLayout(true).catch(() => {});
  emit('status', s);
}

export async function refreshStatus() {
  try { applyStatus(await api.get('/api/status')); } catch (e) {
    // No answer at all: the service stopped or can't be reached, so the
    // connection shows as offline even while the live socket hasn't noticed yet.
    if (unanswered(e)) liveUnanswered();
  }
}

// The live connection (core) reports; the store follows (and the Now block, shell/now-state.js).
on('reconnected', () => { loadProfiles().catch(() => {}); refreshStatus(); });
on('live-profile', (p) => setProfileInfo(p));
document.addEventListener('visibilitychange', () => { if (!document.hidden) refreshStatus(); });

/* ─── Unsaved work: leaving a view, closing the tab, a new version ─── */

/** Unsaved work as a sentence: "Not saved yet: the curve of Front intake." */
const unsavedText = (what) => t('unsaved', { what: formatList(what) });
let askingToLeave = false;
let reloading = false;
/** Counts the address changes followed: only the last one goes on once its page has loaded. */
let follows = 0;
/** An address whose page is loading, and the address of the view still on show. @type {{ target: string, from: string } | null} */
let loading = null;

/**
 * Follows the address bar (a `hashchange`). When the view on show has unsaved work
 * the new one would drop, the address goes back and the user is asked first. A
 * page that isn't loaded yet loads before that, as its view's key is its own
 * (core.js, `viewKey`); the view on show stays meanwhile.
 * @param {HashChangeEvent} [e]
 */
export async function followAddress(e) {
  const mine = ++follows;
  const target = location.hash;
  // The address before the change: a page may have updated it in place (Settings'
  // menu does), so the event knows it better than the router.
  let from = routedHash();
  try { if (e?.oldURL) from = new URL(e.oldURL).hash; } catch { /* keep the router's */ }
  // An address whose page was still loading never showed: back is the view on show.
  if (loading && from === loading.target) from = loading.from;
  loading = null;
  if (!isRoute(target) || target === from) { route(true); return; }
  if (askingToLeave) { history.replaceState(history.state, '', from); return; }
  loading = { target, from };
  try { await loadPageOf(target); } catch { /* route() shows that it couldn't load */ }
  if (mine !== follows) return;
  loading = null;
  const what = unsavedWork(viewKey(target));
  if (what.length) {
    history.replaceState(history.state, '', from);
    askingToLeave = true;
    let leave;
    try {
      leave = await confirmDialog({ title: t('leaveTitle'), message: unsavedText(what), confirm: t('leave'), cancel: t('stay') });
    } finally { askingToLeave = false; }
    if (!leave) return;
    history.replaceState(history.state, '', target);
  }
  route(true);
}

// Closing or reloading the tab: the browser asks with its own words.
window.addEventListener('beforeunload', (e) => {
  if (!reloading && unsavedWork(null).length) e.preventDefault();
});

/** Loads the website again (the address keeps the view), without asking about unsaved work. */
function reloadPage() {
  reloading = true;
  location.reload();
}

/** The service version this page came with, and one the user chose to keep working on. */
let pageVersion = null;
let stayedOn = null;
let askingVersion = false;
/**
 * The service restarted as another version (an update): old code must not keep
 * running against it, so the page loads again, in the same view. Unsaved work is
 * asked about first; once it is saved the page reloads (the status comes every few
 * seconds), though never while the user types in a field.
 */
async function checkVersion(v) {
  if (typeof v !== 'string' || !v) return;
  if (pageVersion === null) { pageVersion = v; return; }
  if (askingVersion) return;
  const what = unsavedWork(null);
  const step = versionStep(pageVersion, v, { unsaved: what.length > 0, stayed: stayedOn });
  if (step === 'reload') {
    const a = document.activeElement;
    const typing = a instanceof HTMLTextAreaElement || a?.isContentEditable || (a instanceof HTMLInputElement && !['checkbox', 'radio', 'range', 'button', 'color'].includes(a.type));
    // Not under the user's fingers: once they leave the field. An install asked
    // for from this page reloads at once.
    if (!typing || installRequested()) reloadPage();
    else a.addEventListener('blur', () => setTimeout(() => checkVersion(v), 0), { once: true });
    return;
  }
  if (step !== 'ask') return;
  askingVersion = true;
  let reload;
  try {
    reload = await confirmDialog({
      title: t('versionTitle', { version: v }),
      message: `${t('versionText', { old: pageVersion })} ${unsavedText(what)}`,
      confirm: t('reloadNow'), cancel: t('later'), danger: false,
    });
  } finally { askingVersion = false; }
  if (reload) { reloadPage(); return; }
  stayedOn = v;
  toast(t('versionToast', { version: v }), { kind: 'warn', timeout: 600000, action: { label: t('reloadNow'), run: reloadPage } });
}
// The tray app's window calls this when it sees the service restart as another
// version (an older page without it is simply reloaded by the app).
Object.defineProperty(window, 'candelaServiceVersion', { value: (/** @type {string} */ v) => { checkVersion(v); }, configurable: true });

/**
 * Marks Settings in the navigation while an update is ready, shows the banner
 * that says so, and offers once to see what's new after an update.
 */
let updateCheckedAt = 0;
let lastUpdate = null;
async function refreshUpdateBadge(force = false) {
  if (!force && Date.now() - updateCheckedAt < 60000) return;
  updateCheckedAt = Date.now();
  let st;
  try { st = await api.get('/api/update'); } catch { return; }
  lastUpdate = st;
  const a = isObj(st?.available) ? st.available : null;
  // Put off, skipped or gone back from: nothing points it out.
  updateReady.value = a && !st.choice ? String(a.version ?? '') : '';
  if (st?.firmware) import('./firmware.js').then((m) => m.watchFirmware(), () => {});
  packagesReady.value = Array.isArray(st?.packages) ? st.packages.map(String) : [];
  showUpdateBanner();
  offerWhatsNew(st);
}
function showUpdateBanner() {
  setBanner('update', updateBanner(lastUpdate, { here: onThisPc() }));
}
on('status', () => { refreshUpdateBadge(); });
on('route', () => { if (lastUpdate) showUpdateBanner(); });
// Settings › Updates changed something (a check, an install): look again now.
on('update-changed', () => { refreshUpdateBadge(true); });
// The live status names the version too, so a page notices an update at once.
on('status-live', (m) => { checkVersion(m?.version); });

/* ─── Profiles (shared by the Now block and pages) ─── */

function setProfileInfo(p) {
  const prev = store.profile.active;
  const before = JSON.stringify([store.profile, store.profileNames, store.profileSummary]);
  const active = p.active ?? store.profile.active;
  store.profile = {
    active,
    selected: p.selected !== undefined ? p.selected : active,
    auto: p.auto !== undefined ? p.auto : null,
    // The rule in effect's place in `games.auto_profiles` (null: none, an alert's, or an older service).
    autoIndex: Number.isInteger(p.auto_index) ? p.auto_index : null,
    supportsAuto: p.auto !== undefined || p.selected !== undefined || store.profile.supportsAuto,
    // Quick lighting covering the profile's lighting (`/api/lighting/quick`): { name, effect } or null.
    quick: isObj(p.quick) ? p.quick : null,
  };
  if (Array.isArray(p.profiles)) store.profileNames = p.profiles;
  // What each profile sets (only GET /api/profiles says it).
  if (isObj(p.summary)) store.profileSummary = p.summary;
  // Live status repeats this every second: only react to real changes.
  if (JSON.stringify([store.profile, store.profileNames, store.profileSummary]) === before) return;
  emit('profile', store.profile);
  if (prev && prev !== active) {
    store.scene = null;
    emit('profile-switched', store.profile);
  }
}

export async function loadProfiles() {
  const p = await api.get('/api/profiles');
  if (isObj(p)) setProfileInfo(p);
  return p;
}

export async function activateProfile(name) {
  const hadAuto = isObj(store.profile.auto) ? store.profile.auto : null;
  try {
    await api.post(`/api/profiles/${enc(name)}/activate`);
    await loadProfiles();
    toast(hadAuto ? t('switchedAuto', { name, until: autoUntil(hadAuto) }) : t('switched', { name }), { kind: 'ok' });
  } catch (e) {
    reportError(e, t('switchFailed', { name }));
  }
}

/** Shows or hides menus the service doesn't offer (fan control) once that is known. */
export function applyFeatures() {
  const fans = store.features.fans === true;
  for (const el of document.querySelectorAll('[data-feature="fans"]')) el.hidden = !fans;
}
on('features', applyFeatures);

/**
 * The optional pages of the navigation and search (Device capture while its
 * module is on, on the PC Candela runs on), from each status
 * (`optional_modules`, shell/pages.js `extraPages`): turned on or off on
 * the Modules page, here or in another window, the item comes or goes with the
 * next status, without a reload.
 */
export function initCaptureNav() {
  const sync = () => {
    const now = extraPages(store.status);
    const was = navExtras.peek();
    if (now.size !== was.size || [...now].some((p) => !was.has(p))) navExtras.value = now;
  };
  on('status', sync);
  sync();
}

/* ─── Pages load ahead of opening ─── */

/** How long the pointer or the focus rests on a link before its page loads, in ms. */
const REST = 65;

/**
 * Pages load the first time they open (core.js, registerPage): a link the
 * pointer rests on, or that the keyboard rests on, loads its page ahead, and so
 * does pressing it, so the page opens at once.
 */
export function preloadOnIntent() {
  /** @param {EventTarget | null} t */
  const linkOf = (t) => (t instanceof Element ? t.closest('a[href^="#/"]') : null);
  let timer = 0;
  /** @type {Element | null} */
  let resting = null;
  /** @param {Event} e */
  const rest = (e) => {
    const a = linkOf(e.target);
    if (a === resting) return;
    resting = a;
    clearTimeout(timer);
    if (a) timer = setTimeout(() => preloadPage(a.getAttribute('href')), REST);
  };
  document.addEventListener('pointerover', rest);
  document.addEventListener('focusin', rest);
  document.addEventListener('pointerdown', (e) => preloadPage(linkOf(e.target)?.getAttribute('href') ?? null));
}

/* ─── Controls only the PC Candela runs on may use ─── */

/**
 * Whether this page runs on the PC Candela runs on. Other computers (paired, when
 * Candela listens on the network) may watch and control the lighting, but the
 * service refuses changes to the system: settings, fans, screens, modules. An older
 * service doesn't say: yes.
 */
export const onThisPc = () => store.status?.this_pc !== false;

/**
 * Controls only the PC Candela runs on may use: on another computer they stay in
 * view to read, but disabled (inside a disabled fieldset, so controls added later
 * are too); on this PC `el` is returned as it is.
 * @param {HTMLElement} el
 * @returns {HTMLElement}
 */
export function thisPcOnly(el) {
  return onThisPc() ? el : h('fieldset', { class: 'disabled-group', disabled: true }, el);
}
