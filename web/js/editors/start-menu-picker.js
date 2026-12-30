// @ts-check
// Choosing a program to start: the shortcuts of this PC's Start menu (`GET
// /api/programs/start-menu`) with a search over them, or a program's path pasted
// into the search. Resolves with its path and name.

import { html, nothing } from '../base/lit.js';
import { apiMaybe } from '../core.js';
import { isObj } from '../lib/util.js';
import { messages } from '../lib/i18n.js';
import { cleanPath, fileName, isProgramPath, titleOf } from '../lib/companions.js';
import { openDialog } from '../kit/dialog.js';
import { programIcon } from './program-picker.js';
import '../kit/button.js';
import '../kit/input.js';
import '../kit/list.js';

/** The words it shows, in one place for translations. */
const t = messages('games.start-menu', {
  title: 'Choose a program',
  search: 'Search, or paste a path',
  searchLabel: 'Search the Start menu, or paste a program’s path',
  list: 'Programs in the Start menu',
  use: 'Use {name}',
  loading: 'Loading…',
  none: 'Nothing found. Paste the program’s path, such as C:\\Program Files\\App\\app.exe.',
  notPath: 'Needs the full path of an .exe or a shortcut, such as C:\\Program Files\\App\\app.exe.',
  more: { one: '{n} more: search for it', other: '{n} more: search for them' },
  cancel: 'Cancel',
});

/** Most rows drawn at once. */
const SHOWN = 200;

/**
 * Opens the dialog; resolves with the program, or null when cancelled.
 * @returns {Promise<{ program: string, name: string } | null>}
 */
export function pickStartProgram() {
  return new Promise((resolve) => {
    /** @type {{ name: string, path: string, folder: string }[] | null} */
    let list = null;
    let query = '';
    /** @type {{ program: string, name: string } | null} */
    let picked = null;

    /** @param {string} program @param {string} name */
    const choose = (program, name) => { picked = { program, name }; dlg.close(); };

    const rows = () => {
      const path = cleanPath(query);
      if (/[\\/]/.test(path)) {
        return isProgramPath(path)
          ? html`<div><cd-button icon="plus" label=${t('use', { name: fileName(path) })} @click=${() => choose(path, '')}></cd-button></div>`
          : html`<p class="help">${t('notPath')}</p>`;
      }
      if (!list) return html`<p class="help">${t('loading')}</p>`;
      const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
      const found = list.filter((p) => words.every((w) => `${p.name} ${p.folder}`.toLowerCase().includes(w)));
      if (!found.length) return html`<p class="help">${t('none')}</p>`;
      return html`<cd-list label=${t('list')}>${found.slice(0, SHOWN).map((p) => html`<cd-item open title=${p.path} heading=${p.name} description=${p.folder}
          .graphic=${programIcon({ process: p.name })} @open=${() => choose(p.path, p.name.slice(0, 100))}></cd-item>`)}</cd-list>
        ${found.length > SHOWN ? html`<p class="help">${t('more', { n: found.length - SHOWN })}</p>` : nothing}`;
    };

    const dlg = openDialog({
      heading: t('title'),
      size: 'm',
      tall: true,
      cls: 'pp-dialog',
      // Enter takes the path in the search.
      submit: () => { const path = cleanPath(query); if (isProgramPath(path)) choose(path, ''); },
      body: () => html`<div class="pp-bar"><cd-input autofocus type="search" label=${t('searchLabel')} hide-label placeholder=${t('search')} .value=${query}
          @input=${(/** @type {any} */ e) => { query = e.target.value ?? ''; dlg.requestUpdate(); }}></cd-input></div>
        <div class="pp-list">${rows()}</div>`,
      footer: html`<cd-button label=${t('cancel')} @click=${() => dlg.close()}></cd-button>`,
      onClose: () => resolve(picked),
    });
    apiMaybe('/api/programs/start-menu').catch(() => null).then((r) => {
      list = (Array.isArray(r?.programs) ? r.programs : []).filter((/** @type {any} */ p) => isObj(p) && p.path)
        .map((/** @type {any} */ p) => ({ path: String(p.path), name: String(p.name || titleOf({ program: String(p.path) })), folder: String(p.folder || '') }));
      dlg.requestUpdate();
    });
  });
}
