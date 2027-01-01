// Sharing files: export (a .json download or the clipboard) and import (pasted or
// picked, checked and previewed by the service before it is saved), for components,
// device rules and game adapters.

import { isObj } from '../lib/util.js';
import { api, apiMaybe, btn, h, reportError, toast } from '../core.js';
import { html, live, nothing } from '../base/lit.js';
import { openDialog } from '../kit/dialog.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/file-drop.js';
import '../kit/layout.js';
import { openMenu } from '../ui.js';
import { formatList, messages } from '../lib/i18n.js';
import { moduleName } from '../lib/module-words.js';
import { serviceNote } from '../lib/service-notes.js';
import { loadArea } from '../language.js';
import { downloadText } from './components.js';

/** The words of the share menu and the import dialog, in one place for translations (the shell's, as several pages have it). */
const t = messages('shell.share', {
  share: 'Share',
  save: 'Save as a .json file',
  saveDetail: 'To send to a friend, who imports it',
  copy: 'Copy as text',
  copyDetail: 'To paste into a chat or a forum post',
  notRead: 'Couldn’t read the file',
  'share.component': 'Share this device type',
  'share.device': 'Share this device rule',
  'share.adapter': 'Share this game adapter',
  copied: 'Copied',
  notCopied: 'Couldn’t copy',
  saved: '{name} is saved',
  theFile: 'The file',
  title: 'Import a file',
  titleGame: 'Import a game',
  drop: 'Choose a .json file, or drop it here',
  text: 'The file’s text',
  paste: 'Or paste the file’s text here (JSON)',
  what: 'What the file is',
  'kind.component': 'Device type',
  'kind.device': 'Device rule',
  'kind.adapter': 'Game adapter',
  version: 'Version {n}',
  by: 'by {name}',
  like: 'opened like {name}',
  fits: 'fits {names}',
  leds: { one: '{n} LED', other: '{n} LEDs' },
  for: 'For {names}.',
  reads: 'This adapter reads the following. Save it only if you trust whoever sent it.',
  clash: '{clash}. Rename or delete that file first.',
  replaces: 'Replaces your file with this id.',
  same: 'You have this exact file already.',
  experimental: 'Devices opened by a rule are experimental: Candela uses them with experimental drivers on (Modules).',
  toGames: 'This is a game adapter: import it on the Games page (⋯ → Import a game).',
  toModules: 'This kind of file isn’t imported here: import it on the Modules page.',
  cantImport: 'Can’t be imported.',
  cancel: 'Cancel',
  saveIt: 'Save',
  replaceIt: 'Replace',
  saving: 'Saving…',
  saveFailed: 'Couldn’t save it',
});

/** The kinds of shared files. */
const SHARE_KINDS = ['component', 'device', 'adapter'];

/** A kind's name in the import dialog. @param {string} kind */
const KIND_NAME = (kind) => (SHARE_KINDS.includes(kind) ? t(/** @type {'kind.device'} */ (`kind.${kind}`)) : kind);

/** A file's text as it is shared: indented, with a final newline. */
export const shareText = (obj) => `${JSON.stringify(obj, null, 2)}\n`;

/** Copies text to the clipboard; true when it worked. */
async function copy(text) {
  try { await navigator.clipboard.writeText(text); return true; } catch { /* no permission, or not https */ }
  const ta = h('textarea', { style: 'position:fixed;left:-9999px;opacity:0' });
  ta.value = text;
  document.body.append(ta);
  ta.select();
  let ok;
  try { ok = document.execCommand('copy'); } catch { ok = false; }
  ta.remove();
  return ok;
}

/**
 * The ways to share a file, as <cd-menu> items (kit/menu.js): save the .json or copy
 * it. `file()` returns `{ name, text }` (or a promise of it, null when it can't be
 * shared yet).
 */
export function shareItems({ file }) {
  const get = async () => {
    try { return await file(); } catch (e) { reportError(e, t('notRead')); return null; }
  };
  return [
    { label: t('save'), detail: t('saveDetail'), icon: 'download', run: async () => { const f = await get(); if (f) downloadText(f.name, f.text); } },
    { label: t('copy'), detail: t('copyDetail'), icon: 'copy', run: async () => {
      const f = await get();
      if (!f) return;
      const ok = await copy(f.text);
      toast(ok ? t('copied') : t('notCopied'), { kind: ok ? 'ok' : 'error', timeout: ok ? 1600 : 4000 });
    } },
  ];
}

/** A "Share" button with {@link shareItems} as its menu. */
export function shareButton({ kind, file, sm = true }) {
  const items = shareItems({ file }).map(({ run, ...i }) => ({ ...i, onSelect: run }));
  const b = btn(t('share'), () => openMenu(b, items), { sm, icon: 'upload', title: t(/** @type {'share.device'} */ (`share.${kind}`)) });
  b.setAttribute('aria-haspopup', 'menu');
  b.setAttribute('aria-expanded', 'false');
  return b;
}

/**
 * The import dialog: paste a file or pick one; the service checks it and says what
 * it is before anything is saved. `kinds`: the kinds this place takes (others are
 * refused with a pointer to where they go); `onSaved(result)` after saving.
 * @param {{ kinds?: string[], onSaved?: (result: any) => void }} [options]
 */
export function openImportDialog({ kinds = ['component', 'device', 'adapter'], onSaved } = {}) {
  let text = '';
  /** What the service said of the text: `{ item, … }`, or why it can't be imported. @type {{ result?: any, elsewhere?: string, error?: string } | null} */
  let answer = null;
  let timer = 0;
  // Module names for the preview ("For Lian Li UNI HUB (SL-INF)").
  let names = {};
  Promise.all([apiMaybe('/api/modules'), loadArea('catalogue')]).then(([r]) => { names = Object.fromEntries((r?.modules || []).map((m) => [m.id, moduleName(m.name)])); dlg.requestUpdate(); }).catch(() => {});
  let seq = 0;
  /** The file, when it can be saved. */
  const checked = () => answer?.result || null;

  async function check() {
    const mine = ++seq;
    const sent = text.trim();
    answer = null;
    dlg.requestUpdate();
    if (!sent) return;
    let next;
    try {
      const r = await api.post('/api/import', { text: sent });
      next = kinds.includes(r.kind) ? { result: r } : {
        elsewhere: t(r.kind === 'adapter' ? 'toGames' : 'toModules'),
      };
    } catch (e) { next = { error: e.message }; }
    if (mine !== seq) return;
    answer = next;
    dlg.requestUpdate();
  }

  /** What the file is, before it is saved. @param {any} r */
  function preview(r) {
    const it = isObj(r.item) ? r.item : {};
    const d = isObj(it.details) ? it.details : {};
    const facts = [];
    if (r.kind === 'device') facts.push(`USB ${d.usb}`, t('like', { name: String(d.like) }));
    if (r.kind === 'component') { if (d.led_count != null) facts.push(t('leds', { n: d.led_count })); if (Array.isArray(d.fits) && d.fits.length) facts.push(t('fits', { names: formatList(d.fits.map(String)) })); }
    if (r.kind === 'adapter') { if (d.type) facts.push(d.type); if (d.process) facts.push(d.process); }
    const where = Array.isArray(r.modules) && r.modules.length ? r.modules : [];
    return html`<section class="dlg-part" aria-label=${t('what')}>
        <div class="dlg-part-head"><h3>${it.name || it.id}</h3><cd-badge>${KIND_NAME(r.kind)}</cd-badge>${it.version > 1 ? html`<cd-badge>${t('version', { n: it.version })}</cd-badge>` : nothing}</div>
        <p class="help">${[it.vendor, `id ${it.id}`, ...facts, it.author ? t('by', { name: it.author }) : null].filter(Boolean).join(' · ')}</p>
        ${it.description ? html`<p>${it.description}</p>` : nothing}
        ${where.length ? html`<p class="help">${t('for', { names: formatList(where.map((id) => names[id] || id)) })}</p>` : nothing}
      </section>
      ${Array.isArray(d.reads) && d.reads.length ? html`<cd-note tone="warn"><p>${t('reads')}</p><p>${d.reads.map((x, i) => html`${i ? ', ' : ''}<code>${String(x)}</code>`)}</p></cd-note>` : nothing}
      ${r.clash ? html`<cd-note tone="bad" text=${t('clash', { clash: r.clash })}></cd-note>` : nothing}
      ${r.existing === 'own' ? html`<cd-note tone="warn" text=${t('replaces')}></cd-note>` : nothing}
      ${r.existing === 'same' ? html`<cd-note text=${t('same')}></cd-note>` : nothing}
      ${(Array.isArray(r.notes) ? r.notes : []).map((n) => html`<cd-note text=${serviceNote(n)}></cd-note>`)}
      ${r.kind === 'device' ? html`<cd-note text=${t('experimental')}></cd-note>` : nothing}`;
  }

  async function save() {
    const replace = checked()?.existing === 'own';
    try {
      const r = await api.post('/api/import', { text: text.trim(), save: true, replace });
      const notes = Array.isArray(r?.notes) ? r.notes.filter(Boolean).map(serviceNote) : [];
      toast([t('saved', { name: r?.item?.name || t('theFile') }), ...notes].join('. '), { kind: 'ok', timeout: notes.length ? 8000 : 3500 });
      dlg.close();
      onSaved?.(r);
    } catch (e) { reportError(e, t('saveFailed')); }
  }

  const typed = (e) => { text = e.target.value; clearTimeout(timer); timer = setTimeout(check, 300); };
  const picked = async (e) => {
    const f = e.target.files[0];
    if (!f) return;
    text = await f.text();
    check();
  };
  const dlg = openDialog({
    heading: t(kinds.length === 1 && kinds[0] === 'adapter' ? 'titleGame' : 'title'),
    size: 'm',
    tall: true,
    body: () => html`<cd-stack gap="l">
      <cd-file-drop label=${t('drop')} accept=".json,application/json" max-size=${256 * 1024} @change=${picked}></cd-file-drop>
      <textarea autofocus class="share-text" rows="5" spellcheck="false" aria-label=${t('text')} placeholder=${t('paste')}
        .value=${live(text)} @input=${typed}></textarea>
      <cd-stack aria-live="polite">${answer?.result ? preview(answer.result) : nothing}${answer?.elsewhere ? html`<cd-note tone="warn" text=${answer.elsewhere}></cd-note>` : nothing}${answer?.error
  ? html`<cd-note tone="bad" heading=${t('cantImport')} text=${answer.error}></cd-note>` : nothing}</cd-stack>
    </cd-stack>`,
    footer: () => html`<cd-button label=${t('cancel')} @click=${() => dlg.close()}></cd-button>
      <cd-button data-role="save" primary label=${checked()?.existing === 'own' ? t('replaceIt') : t('saveIt')} busy-label=${t('saving')}
        ?disabled=${!checked() || !!checked().clash} @click=${(e) => e.currentTarget.run(save)}></cd-button>`,
  });
  return dlg;
}
