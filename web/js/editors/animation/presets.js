// @ts-check
// Presets: ready-made animations and the user's own, as moving tiles in groups with a
// search. Choosing one replaces the animation (undo brings it back) or adds its tracks.
// The user's own come first; they can be renamed and deleted here, and the editor keeps
// a new one with "Save as preset" (saveAsPreset).

import { html, nothing } from '../../base/lit.js';
import { toast } from '../../core.js';
import { openDialog, confirmDialog } from '../../kit/dialog.js';
import { messages } from '../../lib/i18n.js';
import { LIMITS } from '../../lib/animations.js';
import { askName } from '../ask-name.js';
import { changeLibrary, freeId, library, loadLibrary } from './data.js';
import { groupName } from './words.js';
import './tiles.js';
import '../../kit/button.js';
import '../../kit/input.js';
import '../../kit/menu.js';
import '../../kit/segmented.js';

const t = messages('lighting.animation.presets', {
  title: 'Presets',
  search: 'Find a preset',
  replace: 'Replace',
  add: 'Add tracks',
  how: 'When chosen',
  none: 'Nothing found.',
  noOwn: 'Your own presets show here once you keep one with Save as preset.',
  more: 'More for {name}',
  rename: 'Rename',
  delete: 'Delete',
  deleteHeading: 'Delete {name}?',
  deleteText: 'Animations made from it keep their look.',
  deleted: '{name} deleted.',
  saveTitle: 'Save as preset',
  saved: 'Kept as {name}.',
  cancel: 'Close',
  export: 'Export…',
  exportHelp: 'Your own animations and areas in a pack, for another PC',
  full: 'You have {n} presets of your own, as many as there can be. Delete one first.',
  tooMany: 'Only {n} tracks fit: the last ones were left out.',
});

/** The preset groups in their order (contract 3); others follow. */
const GROUPS = ['hits', 'alerts', 'wins', 'status', 'racing', 'nature', 'motion', 'calm'];

/** @typedef {import('./data.js').Preset} Preset */

/**
 * The presets in their groups, the user's own first, filtered by `query`.
 * @param {{ presets: Preset[], own: import('./data.js').Own[] }} lib @param {string} group @param {string} query
 * @returns {{ group: string, items: { id: string, name: string, animation: any, own: boolean }[] }[]}
 */
export function presetGroups(lib, group, query) {
  const q = query.trim().toLowerCase();
  const fits = (/** @type {string} */ name, /** @type {string} */ g) => !q || name.toLowerCase().includes(q) || groupName(g).toLowerCase().includes(q);
  const own = lib.own.filter((o) => fits(o.name, 'own')).map((o) => ({ id: o.id, name: o.name, animation: o.animation, own: true }));
  const ids = [...new Set([...GROUPS, ...lib.presets.map((p) => p.group)])].filter((g) => lib.presets.some((p) => p.group === g));
  const out = [{ group: 'own', items: own }, ...ids.map((g) => ({
    group: g,
    items: lib.presets.filter((p) => p.group === g && fits(p.name, g)).map((p) => ({ id: p.id, name: p.name, animation: p.animation, own: false })),
  }))];
  return out.filter((g) => (group === 'all' || g.group === group) && (g.items.length || (g.group === 'own' && group === 'own')));
}

/** The animation after a preset is added to it: its tracks after the ones there, as many as fit. @param {any} now @param {any} preset */
export function withPresetAdded(now, preset) {
  const tracks = [...(now?.tracks ?? []), ...(preset?.tracks ?? [])];
  if (tracks.length > LIMITS.tracks) toast(t('tooMany', { n: LIMITS.tracks }), { kind: 'warn' });
  return { ...now, tracks: tracks.slice(0, LIMITS.tracks) };
}

/**
 * Opens the presets. Resolves to the animation chosen and whether its tracks are to be
 * added, or null.
 * @returns {Promise<{ animation: any, add: boolean } | null>}
 */
export function choosePreset() {
  let group = 'all', query = '', add = false;
  return new Promise((resolve) => {
    let done = false;
    /** @param {any} animation */
    const pick = (animation) => { done = true; resolve({ animation: structuredClone(animation), add }); dlg.close(); };
    const rename = async (/** @type {{ id: string, name: string }} */ o) => {
      const name = await askName({ title: t('rename'), value: o.name, taken: library.value.own.filter((x) => x.id !== o.id).map((x) => x.name) });
      if (!name) return;
      await changeLibrary((now) => ({ own: now.own.map((x) => (x.id === o.id ? { ...x, name } : x)) }));
      dlg.requestUpdate();
    };
    const remove = async (/** @type {{ id: string, name: string }} */ o) => {
      if (!(await confirmDialog({ heading: t('deleteHeading', { name: o.name }), message: t('deleteText') }))) return;
      const was = library.value.own.find((x) => x.id === o.id);
      await changeLibrary((now) => ({ own: now.own.filter((x) => x.id !== o.id) }));
      dlg.requestUpdate();
      toast(t('deleted', { name: o.name }), {
        undo: was ? async () => { await changeLibrary((now) => ({ own: [was, ...now.own.filter((x) => x.id !== was.id)] })); dlg.requestUpdate(); } : undefined,
      });
    };
    const tabs = () => {
      const lib = library.value;
      const ids = [...new Set([...GROUPS, ...lib.presets.map((p) => p.group)])].filter((g) => lib.presets.some((p) => p.group === g));
      return [{ value: 'all', label: groupName('all') }, { value: 'own', label: groupName('own') }, ...ids.map((g) => ({ value: g, label: groupName(g) }))];
    };
    const body = () => {
      const groups = presetGroups(library.value, group, query);
      return html`<div class="anim-presets">
        <div class="anim-presets-bar">
          <cd-input type="search" label=${t('search')} hide-label placeholder=${t('search')} .value=${query}
            @input=${(/** @type {any} */ e) => { query = e.target.value; dlg.requestUpdate(); }}></cd-input>
          <cd-segmented small label=${t('how')} hide-label .value=${add ? 'add' : 'replace'}
            .options=${[{ value: 'replace', label: t('replace') }, { value: 'add', label: t('add') }]}
            @change=${(/** @type {any} */ e) => { add = e.target.value === 'add'; }}></cd-segmented>
        </div>
        <div class="anim-chips" role="group" aria-label=${t('title')}>
          ${tabs().map((tb) => html`<button type="button" class=${`anim-chip${tb.value === group ? ' is-on' : ''}`} aria-pressed=${String(tb.value === group)}
            @click=${() => { group = tb.value; dlg.requestUpdate(); }}>${tb.label}</button>`)}
        </div>
        ${groups.length ? groups.map((g) => html`<section class="anim-preset-group">
          <h3 class="anim-motion-head">${groupName(g.group)}</h3>
          ${g.items.length ? html`<div class="anim-preset-grid">
            ${g.items.map((p) => html`<div class="anim-preset">
              <button type="button" class="anim-preset-pick" data-preset=${p.id} @click=${() => pick(p.animation)}>
                <cd-anim-tile .animation=${p.animation}></cd-anim-tile><span class="anim-preset-name">${p.name}</span>
              </button>
              ${p.own ? html`<cd-menu class="anim-preset-menu" label=${t('more', { name: p.name })} placement="bottom-end" .items=${[
                { label: t('rename'), icon: 'edit', run: () => rename(p) },
                { separator: true },
                { label: t('delete'), icon: 'trash', danger: true, run: () => remove(p) },
              ]}><cd-button icon-only small icon="more" label=${t('more', { name: p.name })}></cd-button></cd-menu>` : nothing}
            </div>`)}
          </div>` : html`<p class="help">${t('noOwn')}</p>`}
        </section>`) : html`<p class="help">${t('none')}</p>`}
      </div>`;
    };
    const dlg = openDialog({
      heading: t('title'), wide: true, tall: true, body,
      footer: () => html`${library.value.own.length || library.value.areas.length ? html`<cd-button ghost icon="upload" label=${t('export')} title=${t('exportHelp')}
          data-role="export-animations" @click=${() => import('../pack.js').then((m) => m.exportPack({ animations: true }))}></cd-button>` : nothing}
        <cd-button label=${t('cancel')} @click=${() => dlg.close()}></cd-button>`,
      onClose: () => { if (!done) resolve(null); },
    });
    loadLibrary().then(() => dlg.requestUpdate());
  });
}

/**
 * Keeps an animation among the user's own presets, under a name asked for.
 * @param {any} animation @returns {Promise<boolean>}
 */
export async function saveAsPreset(animation) {
  await loadLibrary();
  const own = library.value.own;
  if (own.length >= 128) { toast(t('full', { n: 128 }), { kind: 'warn' }); return false; }
  const name = await askName({ title: t('saveTitle'), taken: own.map((o) => o.name) });
  if (!name) return false;
  await changeLibrary((now) => {
    const same = now.own.find((o) => o.name === name);
    const entry = { id: same?.id ?? freeId(now.own, 'own-'), name, animation };
    return { own: same ? now.own.map((o) => (o.id === same.id ? entry : o)) : [entry, ...now.own] };
  });
  toast(t('saved', { name }));
  return true;
}
