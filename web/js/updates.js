// Updates around every page: the release notes ("What's new") in a dialog, the
// banner that a new version is available, and, once after an update, the offer to
// see what's new. Settings › Updates has the updater's settings.

import { isObj } from './lib/util.js';
import { parseMarkdown } from './lib/markdown.js';
import { api, btn, busy, emit, h, icon, reportError, storage, toast } from './core.js';
import { openDialog } from './kit/dialog.js';
import { html, nothing } from './base/lit.js';
import { icon as litIcon } from './base/element.js';
import { formatDate, messages } from './lib/i18n.js';

// The words of updates (lib/i18n.js). This module loads before any translation:
// t() is called only as things show.
const t = messages('shell.updates', {
  noNotes: 'This release has no notes.',
  notesLabel: 'Release notes',
  loadingNotes: 'Loading the release notes…',
  releasePage: 'Release page',
  close: 'Close',
  title: 'What’s new in Candela {version}',
  prerelease: 'Pre-release',
  notesUnsupported: 'This version of the service can’t fetch release notes.',
  notesFailed: 'The release notes couldn’t be fetched: {error}',
  installing: 'Installing Candela {version}… Candela restarts in a moment, and this page reloads with it.',
  needsAdmin: 'Installing it needs administrator rights.',
  installsQuickly: 'It installs in a few seconds; the lighting pauses briefly while Candela restarts.',
  installAdmin: 'Install as administrator',
  installNow: 'Install now',
  available: 'Candela {version} is available.',
  whatsNew: 'What’s new',
  settings: 'Update settings',
  later: 'Later',
  laterSaid: 'Candela asks again in a week. Settings › Updates has the new version until then.',
  laterFailed: 'Couldn’t put the update off',
  wentBack: 'Candela went back from {from} to {to}',
  confirmPrompt: 'Confirm the Windows prompt to install the update',
  installStarted: 'Installing the update: Candela restarts in a moment',
  installFailed: 'Couldn’t install the update',
  starting: 'Starting…',
  updated: 'Candela was updated from {from} to {to}',
  seeNew: 'See what’s new',
});

/* ─── Markdown into elements (text only: nothing in the notes becomes HTML) ─── */

/** @param {import('./lib/markdown.js').Inline[]} list */
function inline(list) {
  return list.map((x) => {
    if (x.t === 'text') return x.v;
    if (x.t === 'code') return h('code', {}, x.v);
    if (x.t === 'strong') return h('strong', {}, inline(x.c));
    if (x.t === 'em') return h('em', {}, inline(x.c));
    return h('a', { href: x.href, target: '_blank', rel: 'noopener noreferrer' }, inline(x.c));
  });
}

/** @param {import('./lib/markdown.js').Block} b @returns {HTMLElement} */
function block(b) {
  if (b.t === 'h') return h(`h${Math.min(6, b.level + 2)}`, { class: 'md-h' }, inline(b.c));
  if (b.t === 'p') return h('p', {}, inline(b.c));
  if (b.t === 'pre') return h('pre', {}, h('code', {}, b.v));
  if (b.t === 'quote') return h('blockquote', {}, inline(b.c));
  if (b.t === 'hr') return h('hr');
  return h(b.ordered ? 'ol' : 'ul', {}, b.items.map((it) => h('li', {}, inline(it.c), it.sub ? block(it.sub) : null)));
}

/** Release notes (Markdown) as an element. @param {string} md */
export function markdownView(md) {
  const blocks = parseMarkdown(md);
  return h('div', { class: 'md' }, blocks.length ? blocks.map(block) : h('p', { class: 'help' }, t('noNotes')));
}

/* ─── "What's new" ─── */

const dateText = (iso) => {
  const d = iso ? new Date(iso) : null;
  return d && !Number.isNaN(d.getTime()) ? formatDate(d, { year: 'numeric', month: 'long', day: 'numeric' }) : '';
};

/**
 * The release notes of a version in a dialog: `release` as `/api/update` has it
 * (`available`), or only `{ version }`, whose notes the service fetches
 * (`GET /api/update/notes`).
 * @param {{ version: string, name?: string, notes?: string, url?: string, published_at?: string | null, prerelease?: boolean }} release
 * @param {{ actions?: HTMLElement[], heading?: string }} [opts]  `heading`: for a release that isn't Candela's own (its notes are never asked for).
 */
export function openReleaseNotes(release, { actions = [], heading = '' } = {}) {
  const meta = h('p', { class: 'rn-meta' });
  const body = h('div', { class: 'rn-body', tabindex: '0', 'aria-label': t('notesLabel') }, h('p', { class: 'help' }, t('loadingNotes')));
  const link = h('a', { class: 'btn ghost left', target: '_blank', rel: 'noopener noreferrer', hidden: true }, icon('external'), h('span', {}, t('releasePage')));
  const close = btn(t('close'), () => dlg.close(), { primary: !actions.length });
  close.autofocus = true;
  const dlg = openDialog({
    heading: heading || t('title', { version: release.version }),
    body: h('div', { class: 'rn' }, meta, body),
    footer: [link, close, ...actions],
    wide: true,
    cls: 'rn-dialog',
  });
  const show = (r) => {
    const when = dateText(r.published_at);
    meta.textContent = [r.name && r.name !== `v${r.version}` && r.name !== r.version ? r.name : null, when, r.prerelease ? t('prerelease') : null].filter(Boolean).join(' · ');
    meta.hidden = !meta.textContent;
    body.replaceChildren(markdownView(String(r.notes || '')));
    if (typeof r.url === 'string' && /^https:\/\//.test(r.url)) { link.href = r.url; link.hidden = false; }
  };
  if (heading || (typeof release.notes === 'string' && release.notes)) show(release);
  else {
    meta.hidden = true;
    api.get(`/api/update/notes?version=${encodeURIComponent(release.version)}`).then((r) => {
      if (dlg.open) show({ ...release, ...r });
    }).catch((e) => {
      if (!dlg.open) return;
      body.replaceChildren(h('p', { class: 'help' }, e.status === 404 || e.missing
        ? t('notesUnsupported')
        : t('notesFailed', { error: e.message })));
    });
  }
  return dlg;
}

/* ─── A new version is available: a banner on every page ─── */

const DISMISSED = 'update.notice.dismissed';
/** Set while this page asked for an install: the reload then comes at once. */
export const INSTALLING = 'update.installing';

/**
 * The banner for `st` (`GET /api/update`; shell/banners.js), or null: a newer
 * version that the user hasn't put off, skipped or gone back from, not shown on
 * Settings (its Updates tab says the same). On another computer only "What's new",
 * and × for that browser: installing and putting off are for this PC.
 * @param {any} st
 * @param {{ here: boolean }} opts
 * @returns {import('./shell/banners.js').Banner | null}
 */
export function updateBanner(st, { here }) {
  const a = isObj(st?.available) ? st.available : null;
  const busyNow = ['downloading', 'installing', 'restarting'].includes(st?.state);
  if (!a || (!busyNow && (st.choice || storage.get(DISMISSED, null) === a.version))) return null;
  if (/^#\/settings(\/|$)/.test(location.hash)) return null;
  const admin = !!st.needs_admin;
  const text = busyNow
    ? t('installing', { version: st.installing || a.version })
    : admin
      ? t('needsAdmin')
      : t('installsQuickly');
  const canInstall = here && !busyNow && st.package !== null;
  const installLabel = admin ? t('installAdmin') : t('installNow');
  /** @param {Event} e */
  const install = (e) => installNow(/** @type {HTMLButtonElement} */ (e.currentTarget), admin);
  return {
    key: 'update',
    tone: 'info',
    // Another version is being installed: only that is said.
    heading: busyNow && st.installing && st.installing !== a.version ? '' : t('available', { version: a.version }),
    text,
    actions: html`<button type="button" class="btn sm" @click=${() => openReleaseNotes(a, {
      actions: canInstall ? [btn(installLabel, (/** @type {Event} */ e) => install(e), { primary: true })] : [],
    })}>${t('whatsNew')}</button>${canInstall
      ? html`<button type="button" class="btn sm primary" @click=${install}>${litIcon('download')}<span>${installLabel}</span></button>`
      : nothing}${canInstall && 'choice' in st ? html`<button type="button" class="btn sm ghost" @click=${() => putOff(a.version)}>${t('later')}</button>` : nothing}<a class="btn sm ghost" href="#/settings/updates">${t('settings')}</a>`,
    dismissible: !busyNow && !(canInstall && 'choice' in st),
    onDismiss: () => storage.set(DISMISSED, a.version),
  };
}

/** "Later": every window of this PC leaves the version alone for a week. @param {string} version */
async function putOff(version) {
  try {
    await api.post('/api/update/choice', { version, choice: 'later' });
    toast(t('laterSaid'), { kind: 'ok', timeout: 6000 });
  } catch (e) {
    reportError(e, t('laterFailed'));
  }
  emit('update-changed');
}

/**
 * Installs the available version; the service restarts into it and the page
 * reloads once it answers as the new version (see shell.js).
 * @param {HTMLButtonElement} button
 * @param {boolean} admin  with administrator rights (Windows asks first)
 */
export async function installNow(button, admin) {
  await busy(button, async () => {
    try {
      sessionStorage.setItem(`candela.${INSTALLING}`, String(Date.now()));
      await api.post(admin ? '/api/update/install_admin' : '/api/update/install');
      toast(admin ? t('confirmPrompt') : t('installStarted'), { kind: 'ok', timeout: 8000 });
    } catch (e) {
      sessionStorage.removeItem(`candela.${INSTALLING}`);
      reportError(e, t('installFailed'));
    }
  }, t('starting'));
}

/** Whether this page asked for an install in the last ten minutes. */
export function installRequested() {
  const at = Number(sessionStorage.getItem(`candela.${INSTALLING}`) || 0);
  return at > 0 && Date.now() - at < 600000;
}

/**
 * Once after an update: says so, with "See what's new" (the notes of the version
 * now running).
 * @param {any} st  `GET /api/update`
 */
export function offerWhatsNew(st) {
  if (!st?.updated_from || !st.current) return;
  const key = `updated.${st.current}`;
  if (storage.get(key) === st.updated_from) return;
  storage.set(key, st.updated_from);
  sessionStorage.removeItem(`candela.${INSTALLING}`);
  if (st.went_back_from === st.updated_from) {
    toast(t('wentBack', { from: st.updated_from, to: st.current }), { kind: 'ok', timeout: 8000 });
    return;
  }
  toast(t('updated', { from: st.updated_from, to: st.current }), {
    kind: 'ok', timeout: 15000,
    action: { label: t('seeNew'), run: () => openReleaseNotes({ version: st.current }) },
  });
}
