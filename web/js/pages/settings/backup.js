// @ts-check
// Settings › General › Backup, its rows and its two side
// sheets (the backups; the parts of a setup file): the whole setup exported to
// one file (passwords and pairing only when asked), a setup file imported in
// two steps (read, then the parts ticked), and the backups the service keeps
// beside its configuration (made before every import, restore and update, and
// by hand), each restored the same way, downloaded or deleted. The routes are
// this PC's only ("Whole setup" in docs/develop/api/settings.md); the words are backup-words.js's.

import { keyed } from '../../lib/page-key.js';
import { html, nothing, repeat, signal } from '../../base/lit.js';
import { api, LONG_TIMEOUT } from '../../lib/api.js';
import { enc } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import { confirmDialog } from '../../kit/dialog.js';
import { toast } from '../../kit/toast.js';
import '../../kit/button.js';
import '../../kit/checkbox.js';
import '../../kit/display.js';
import '../../kit/list.js';
import '../../kit/switch.js';
import { loadProfiles } from '../../shell.js';
import { opened, opener, row, val } from './board.js';
import { Source } from './source.js';
import { here, loadSettings } from './store.js';
import {
  appliedLines, exportLeftOut, factLines, firstTicks, madeWhen, partLines, partTitle, sizeText, whyText,
} from './backup-words.js';

const t = messages('settings.backupCard', {
  export: 'Export the setup',
  exportText: 'Profiles, fans, sensors, screens, audio, themes and every other setting in one file, to keep or to move to another PC.',
  exportButton: 'Export',
  exporting: 'Exporting…',
  exportCouldnt: 'Couldn’t export the setup: {why}',
  secrets: 'Export with passwords',
  secretsText: 'For a backup you keep to yourself.',
  secretsKeep: 'Keep the file to yourself',
  secretsWarn: 'Anyone with this file can pair with Candela and use its passwords and tokens.',
  import: 'Import a setup',
  importText: 'A .candela-setup file. You choose the parts; the setup before is backed up first.',
  untested: 'Turn on untested drivers too',
  untestedText: 'On in the file, off on this PC.',
  importButton: 'Import…',
  chooseFile: 'Choose another file…',
  importFile: 'Setup file to import',
  reading: 'Reading {file}…',
  notASetup: '{file} can’t be imported: {why}',
  from: 'From {name}',
  partsLabel: 'Parts of the setup',
  tick: 'Apply {part}',
  apply: 'Apply',
  applying: 'Applying…',
  cancel: 'Cancel',
  noneTicked: 'Tick the parts to apply.',
  applyCouldnt: 'Couldn’t apply the setup: {why}',
  backups: 'Backups',
  backupsText: 'Made before every import, restore and update. The newest {keep} are kept, {max} at most.',
  backupNow: 'Back up now',
  backingUp: 'Backing up…',
  backedUp: 'Backed up as {name}',
  backupCouldnt: 'Couldn’t back up: {why}',
  backupsLabel: 'Backups',
  noBackups: 'No backups yet',
  loading: 'Loading…',
  listCouldnt: 'Couldn’t list the backups: {why}',
  whyWithSecrets: '{why} · with passwords',
  restore: 'Restore…',
  restoreOf: 'Restore… the backup of {when}',
  download: 'Download {when}',
  remove: 'Delete {when}',
  readCouldnt: 'Couldn’t read the backup: {why}',
  deleteAsk: 'Delete this backup?',
  deleteText: 'The backup made {when} ({why}) goes. This can’t be undone.',
  deleted: 'Backup deleted',
  deleteCouldnt: 'Couldn’t delete the backup: {why}',
  thisPcOnly: 'Only on the PC Candela runs on',
});

/** Where the parts of a setup file are ticked: a side sheet. */
const REVIEW = '#/settings/general/setup-review';

/** Megabytes the service keeps at most, as it says it (`max_bytes`). */
const MAX_BYTES = 256 << 20;

/**
 * A file read, or a backup to restore, waiting for its parts to be ticked.
 * @typedef {{ source: 'file' | 'backup', name: string, file?: Blob, read: Record<string, any>, ticks: string[], untested?: boolean }} Review
 */

/** Starts a download of `href` (the service names the file, unless `name` does). @param {string} href @param {string} [name] */
function download(href, name = '') {
  const a = document.createElement('a');
  a.href = keyed(href);
  a.download = name;
  document.body.append(a);
  a.click();
  a.remove();
}

/** The backups the service keeps (`GET /api/setup/backups`: this PC's only). */
export const backups = new Source(() => api.get('/api/setup/backups'), { when: here });

/** What the rows and the sheets show, and what changes it. */
class Backup {
  /** Draws the rows and the sheets again. */
  #drawn = signal(0);

  secrets = false;
  /** @type {Review | null} */
  review = null;
  /** The file being read. */
  reading = '';
  applying = false;
  /** What the last import or restore did, a line or two, and where it shows. @type {{ at: 'file' | 'backup', lines: string[], warn: boolean } | null} */
  done = null;

  update() { this.#drawn.value++; }

  /** A sheet closed (or the page is left): what was read and not applied is forgotten. */
  closed() {
    if (!this.applying) this.review = null;
    this.done = null;
    this.update();
  }

  /** The page is left: the next export is without passwords again. */
  left() {
    this.secrets = false;
    this.closed();
  }

  /** @param {Event} e */
  async #pick(e) {
    const input = /** @type {HTMLInputElement} */ (e.currentTarget);
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    this.reading = file.name;
    this.done = null;
    this.update();
    try {
      const read = await api.post('/api/setup/import/read', file, { timeout: LONG_TIMEOUT });
      this.review = { source: 'file', name: file.name, file, read, ticks: firstTicks(read?.parts) };
      if (location.hash.startsWith('#/settings')) {
        opened.byClick = true;
        location.hash = REVIEW;
      }
    } catch (err) {
      toast(t('notASetup', { file: file.name, why: err?.message }), { kind: 'error' });
    } finally {
      this.reading = '';
      this.update();
    }
  }

  /** @param {Record<string, any>} b @param {Event} e */
  async #restore(b, e) {
    const button = /** @type {any} */ (e.currentTarget);
    this.done = null;
    await button.run(async () => {
      try {
        const read = await api.get(`/api/setup/backups/${enc(b.name)}/read`, { timeout: LONG_TIMEOUT });
        this.review = { source: 'backup', name: String(b.name), read, ticks: firstTicks(read?.parts) };
      } catch (err) {
        toast(t('readCouldnt', { why: err?.message }), { kind: 'error' });
      }
      this.update();
    });
  }

  /** @param {Event} e */
  async #apply(e) {
    const r = this.review;
    if (!r || !r.ticks.length) return;
    const button = /** @type {any} */ (e.currentTarget);
    this.applying = true;
    this.update();
    await button.run(async () => {
      try {
        const answer = r.source === 'file'
          ? await api.post(`/api/setup/import?parts=${r.ticks.map(enc).join(',')}${r.untested && r.ticks.includes('devices') ? '&untested=true' : ''}`, r.file, { timeout: LONG_TIMEOUT })
          : await api.post(`/api/setup/backups/${enc(r.name)}/restore`, { parts: r.ticks }, { timeout: LONG_TIMEOUT });
        const result = answer?.result ?? {};
        const lines = appliedLines(result);
        const warn = Object.keys(result.refused ?? {}).length > 0 || (result.skipped ?? []).length > 0;
        this.done = { at: r.source, lines, warn };
        this.review = null;
        toast(lines[0], { kind: warn ? 'warn' : 'ok' });
        loadSettings();
        loadProfiles().catch(() => {});
        backups.refresh();
      } catch (err) {
        toast(t('applyCouldnt', { why: err?.message }), { kind: 'error' });
      }
    });
    this.applying = false;
    this.update();
  }

  /** Exports the setup to a file, then says what it left out (`X-Candela-Left-Out`). @param {Event} e */
  async #export(e) {
    const button = /** @type {any} */ (e.currentTarget);
    await button.run(async () => {
      try {
        const res = await fetch(`/api/setup/export${this.secrets ? '?secrets=true' : ''}`, { cache: 'no-store' });
        if (!res.ok) {
          const text = await res.text();
          let why = text.slice(0, 400) || `${res.status}`;
          try { why = JSON.parse(text)?.error || why; } catch { /* the text as it is */ }
          throw new Error(why);
        }
        const name = /filename="([^"]+)"/.exec(res.headers.get('Content-Disposition') ?? '')?.[1] ?? 'Candela-setup.candela-setup';
        const missing = exportLeftOut(res.headers.get('X-Candela-Left-Out'));
        const url = URL.createObjectURL(await res.blob());
        download(url, name);
        setTimeout(() => URL.revokeObjectURL(url), 60_000);
        if (missing) toast(missing, { kind: 'warn' });
      } catch (err) {
        toast(t('exportCouldnt', { why: err?.message }), { kind: 'error' });
      }
    });
  }

  /** @param {Event} e */
  async #backUpNow(e) {
    const button = /** @type {any} */ (e.currentTarget);
    await button.run(async () => {
      try {
        const r = await api.post('/api/setup/backups');
        toast(t('backedUp', { name: String(r?.backup?.name ?? '') }), { kind: 'ok' });
        backups.refresh();
      } catch (err) {
        toast(t('backupCouldnt', { why: err?.message }), { kind: 'error' });
      }
    });
  }

  /** @param {Record<string, any>} b */
  async #delete(b) {
    const when = madeWhen(b);
    const ok = await confirmDialog({ heading: t('deleteAsk'), message: t('deleteText', { when, why: whyText(b) }) });
    if (!ok) return;
    try {
      await api.del(`/api/setup/backups/${enc(b.name)}`);
      if (this.review?.source === 'backup' && this.review.name === b.name) this.review = null;
      toast(t('deleted'), { kind: 'ok' });
      backups.refresh();
    } catch (err) {
      toast(t('deleteCouldnt', { why: err?.message }), { kind: 'error' });
    }
  }

  /** @param {string} id @param {boolean} on */
  #tick(id, on) {
    const r = this.review;
    if (!r) return;
    r.ticks = on ? [...new Set([...r.ticks, id])] : r.ticks.filter((x) => x !== id);
    this.update();
  }

  /** The parts of a read, with their ticks, Apply and Cancel. @param {Review} r */
  #reviewBlock(r) {
    const parts = Array.isArray(r.read?.parts) ? r.read.parts : [];
    return html`<div class="settings-lines settings-review" data-role="setup-review">
      <p class="settings-card-text"><strong>${t('from', { name: r.source === 'backup' ? madeWhen(r.read) : r.name })}</strong>
        ${factLines(r.read, { restore: r.source === 'backup' }).join(' ')}</p>
      <cd-list label=${t('partsLabel')}>${repeat(parts, (/** @type {any} */ p) => p.id, (/** @type {any} */ p) => {
        const id = String(p.id);
        const lines = partLines(p);
        const title = partTitle(id);
        return html`<cd-item data-setup-part=${id} heading=${title} description=${`${lines.holds} · ${lines.replaces}`}
          status=${lines.refused || lines.notes.join(' ')} tone=${lines.refused ? 'bad' : lines.notes.length ? 'warn' : ''} ?dim=${!!lines.refused}
          .start=${html`<cd-checkbox hide-label label=${t('tick', { part: title })} .checked=${r.ticks.includes(id)} ?disabled=${!!lines.refused || this.applying}
            @change=${(/** @type {Event} */ e) => this.#tick(id, /** @type {any} */ (e.currentTarget).checked)}></cd-checkbox>`}></cd-item>`;
      })}</cd-list>
      ${parts.some((/** @type {any} */ p) => p?.id === 'devices' && p.asks_untested) ? html`<div class="settings-line" data-role="setup-untested">
        <cd-checkbox label=${t('untested')} .checked=${!!r.untested} ?disabled=${!r.ticks.includes('devices') || this.applying}
          @change=${(/** @type {Event} */ e) => { r.untested = /** @type {any} */ (e.currentTarget).checked; this.update(); }}></cd-checkbox>
        <span class="settings-muted">${t('untestedText')}</span></div>` : nothing}
      <div class="settings-line">
        <cd-button small primary icon="check" label=${t('apply')} busy-label=${t('applying')} ?disabled=${!r.ticks.length}
          @click=${(/** @type {Event} */ e) => this.#apply(e)}></cd-button>
        <cd-button small label=${t('cancel')} ?disabled=${this.applying} @click=${() => { this.review = null; this.update(); }}></cd-button>
        ${r.ticks.length ? nothing : html`<span class="settings-muted">${t('noneTicked')}</span>`}
      </div>
    </div>`;
  }

  /** What the last import or restore did, under the row that started it. @param {'file' | 'backup'} at */
  #doneNote(at) {
    const d = this.done;
    if (!d || d.at !== at) return nothing;
    return html`<cd-note live tone=${d.warn ? 'warn' : 'ok'} text=${d.lines.join(' ')}></cd-note>`;
  }

  /** The backups, newest first, in a place kept for them while they load. */
  #backupList() {
    const l = backups.value;
    const failed = backups.failed.value;
    let body;
    if (!l) body = failed ? html`<cd-note tone="bad" text=${t('listCouldnt', { why: failed })}></cd-note>` : html`<p class="settings-muted" role="status">${t('loading')}</p>`;
    else if (!Array.isArray(l.backups) || !l.backups.length) body = html`<p class="settings-muted" data-role="no-backups">${t('noBackups')}</p>`;
    else {
      body = html`<cd-list label=${t('backupsLabel')}>${repeat(l.backups, (/** @type {any} */ b) => b.name, (/** @type {any} */ b) => {
        const when = madeWhen(b);
        const restoring = this.review?.source === 'backup' && this.review.name === b.name;
        return html`<cd-item data-backup=${b.name} icon="s-data" heading=${when} description=${[sizeText(b.bytes), b.secrets ? t('whyWithSecrets', { why: whyText(b) }) : whyText(b)].join(' · ')}
          ?selected=${restoring}
          .after=${html`<span class="settings-line">
            <cd-button small label=${t('restore')} full-label=${t('restoreOf', { when })} ?disabled=${this.applying}
              @click=${(/** @type {Event} */ e) => this.#restore(b, e)}></cd-button>
            <cd-button small ghost icon="download" icon-only label=${t('download', { when })}
              @click=${() => download(`/api/setup/backups/${enc(b.name)}`)}></cd-button>
            <cd-button small ghost icon="trash" icon-only label=${t('remove', { when })} ?disabled=${this.applying}
              @click=${() => this.#delete(b)}></cd-button></span>`}></cd-item>`;
      })}</cd-list>`;
    }
    return html`<div class="settings-backup-list" data-role="backups">${body}</div>`;
  }

  /** @param {string} label */
  #fileButton(label) {
    const off = !here();
    return html`<span class="st-file"><input type="file" class="vh settings-setup-file" accept=".candela-setup,application/zip" aria-label=${t('importFile')} tabindex="-1" ?disabled=${off}
        @change=${(/** @type {Event} */ e) => this.#pick(e)}>
      <cd-button small icon="upload" label=${label} ?disabled=${off || !!this.reading || this.applying}
        @click=${(/** @type {Event} */ e) => /** @type {HTMLInputElement | null | undefined} */ (/** @type {HTMLElement} */ (e.currentTarget)
          .closest('.st-file')?.querySelector('input'))?.click()}></cd-button></span>`;
  }

  /** The card's rows. */
  rows() {
    void this.#drawn.value;
    const off = !here();
    const l = backups.value;
    const list = Array.isArray(l?.backups) ? l.backups : [];
    const failed = backups.failed.value;
    const keep = Number(l?.keep) || 10;
    const max = sizeText(Number(l?.max_bytes) || MAX_BYTES);
    const text = off ? t('thisPcOnly') : !l ? (failed ? t('listCouldnt', { why: failed }) : t('loading')) : list.length ? madeWhen(list[0]) : t('noBackups');
    return html`
      ${row({
        id: 'setup-backups', heading: t('backups'), help: t('backupsText', { keep, max }),
        content: html`${off ? val(text, { dim: true }) : opener('#/settings/general/setup-backups', t('backups'), text)}
          <cd-button small label=${t('backupNow')} busy-label=${t('backingUp')} ?disabled=${off || this.applying}
            @click=${(/** @type {Event} */ e) => this.#backUpNow(e)}></cd-button>`,
      })}
      ${row({
        id: 'setup-export', heading: t('export'), help: t('exportText'),
        content: html`<cd-button small icon="download" label=${t('exportButton')} busy-label=${t('exporting')} ?disabled=${off}
          @click=${(/** @type {Event} */ e) => this.#export(e)}></cd-button>`,
      })}
      ${row({
        id: 'setup-secrets', heading: t('secrets'), help: `${t('secretsText')} ${t('secretsWarn')}`,
        aside: this.secrets ? t('secretsKeep') : '', tone: 'warn',
        content: html`<cd-switch label=${t('secrets')} hide-label .checked=${this.secrets} ?disabled=${off}
          @change=${(/** @type {Event} */ e) => { this.secrets = /** @type {HTMLInputElement} */ (e.currentTarget).checked; this.update(); }}></cd-switch>`,
      })}
      ${row({ id: 'setup-import', heading: t('import'), help: t('importText'),
        aside: this.reading ? t('reading', { file: this.reading }) : '', content: this.#fileButton(t('importButton')) })}`;
  }

  /** The side sheet of the backups: the list, or the parts of the one to restore. */
  backupsSheet() {
    void this.#drawn.value;
    if (!here()) return html`<p class="settings-muted">${t('thisPcOnly')}</p>`;
    return this.review?.source === 'backup' ? this.#reviewBlock(this.review) : html`${this.#doneNote('backup')}${this.#backupList()}`;
  }

  /** The side sheet of a setup file read: its parts, then what the import did. */
  importSheet() {
    void this.#drawn.value;
    if (this.review?.source === 'file') return this.#reviewBlock(this.review);
    return html`${this.#doneNote('file')}<div>${this.#fileButton(t('chooseFile'))}</div>`;
  }
}

/** The one state, for the rows and the sheets. */
export const backup = new Backup();
