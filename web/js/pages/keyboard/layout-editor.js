// @ts-check
// The dialog that makes a keyboard layout or changes one: which layout of Windows' it
// types like, whose letters it has, two keys at a time changed over on a drawn keyboard,
// accents that type at once, and where it goes in the user's list.

import { api, storage, toast } from '../../core.js';
import { html, nothing } from '../../base/lit.js';
import { confirmDialog, openDialog } from '../../kit/dialog.js';
import '../../kit/button.js';
import '../../kit/display.js';
import '../../kit/form-row.js';
import '../../kit/input.js';
import '../../kit/keyboard.js';
import '../../kit/layout.js';
import '../../kit/segmented.js';
import '../../kit/select.js';
import '../../kit/switch.js';
import { MAX_NAME, languageName, likelyShape, swapped } from '../../lib/keyboard.js';
import { language, messages } from '../../lib/i18n.js';
import { enc } from '../../lib/util.js';
import { TIMEOUT, addedText, asDraft, asksText, free, nameFor, nameOf, trouble } from './layout-words.js';

/** @typedef {import('./layout-words.js').View} View @typedef {import('./layout-words.js').Layout} Layout */
/** @typedef {import('./layout-words.js').Draft} Draft @typedef {import('./layout-words.js').Drawn} Drawn */

const t = messages('keyboard.editor', {
  loading: 'Loading…',
  title: 'New layout',
  name: 'Name',
  nameHelp: 'What Windows calls it in your list of keyboards.',
  base: 'Types like',
  baseHelp: 'What the keys type, and where, unless you move them.',
  letters: 'Letters as on',
  lettersHelp: 'Choose the layout that is printed on your keyboard: each letter goes where that one has it. Everything else stays where the layout above has it.',
  lettersStay: 'The same layout',
  groupMine: 'In your list',
  groupAll: 'All of Windows’ layouts',
  accents: 'Accent keys',
  accentsText: 'Type at once',
  accentsHelp: 'Keys such as ´ and ^ (dead keys) wait for the next letter: ´ and then e types é. At once, they type their own sign, which is what programming needs.',
  language: 'Language',
  languageHelp: 'Windows lists keyboards by language.',
  instead: 'In place of {base}',
  insteadText: 'Take {base} out of my list',
  insteadHelp: 'Win+Space then has one keyboard less to go through. Candela puts {base} back when you remove this layout.',
  keys: 'Keys',
  keysText: 'Click two keys to change them over, or press them on your keyboard. Shortcuts move with their letter: Ctrl+Z is on the key that types Z.',
  shape: 'Shape',
  shapeIso: 'European',
  shapeAnsi: 'American',
  undo: 'Undo',
  putBack: 'Put my changes back',
  nothingChanged: 'Nothing is different yet: choose which keyboard the letters go by, or change two keys over.',
  changed: { one: '{n} key types something else than in {base}.', other: '{n} keys type something else than in {base}.' },
  cancel: 'Cancel',
  close: 'Close',
  save: 'Save',
  saving: 'Saving…',
  remove: 'Remove',
  unsavedNew: 'the new layout',
  unsavedChange: 'the changes to “{name}”',
  removed: '“{name}” is gone.',
  removeHeading: 'Remove “{name}”?',
  removeText: 'It leaves your list of keyboards and this PC. Windows asks for your permission.',
  removeBack: 'It leaves your list of keyboards and this PC, and {base} comes back into your list. Windows asks for your permission.',
});

/**
 * @param {View} view
 * @param {Layout | null} layout  null: a new one.
 * @param {Partial<Draft> | undefined} start  What a new one starts with.
 * @param {(view: View) => void} onView  Gets what the service says after each change.
 */
export function editLayout(view, layout, start, onView) {
  const mine = view.windows.filter((w) => w.mine && w.usable);
  const others = view.windows.filter((w) => !w.mine && w.usable);
  const first = mine[0]?.id ?? others[0]?.id ?? '';
  /** The layout being edited: a new one has an id once the service has it. */
  let id = layout?.id ?? null;
  /** @type {Draft} */
  const draft = layout ? asDraft(layout)
    : { name: '', base: first, letters: null, swaps: [], accents_at_once: false, language: null, instead: false, ...start };
  if (!draft.name) draft.name = free(view, nameFor(view, draft));
  /** The name follows what is chosen until the user writes one. */
  let ownName = !!layout;
  let saved = JSON.stringify(draft);
  let shape = String(storage.get('keyboard.shape') || likelyShape(draft.letters ?? draft.base));
  /** What the keys type. @type {Drawn | null} */
  let drawn = null;
  let asked = 0;
  let error = '';
  let working = false;

  /** Asks for the keys of the draft; an answer that comes after a later question is dropped. */
  async function draw() {
    const n = ++asked;
    try {
      const { base, letters, swaps, accents_at_once } = draft;
      const shown = await api.post('/api/keyboard/preview', { base, letters, swaps, accents_at_once });
      if (n !== asked) return;
      drawn = shown;
      error = '';
    } catch (e) {
      if (n !== asked) return;
      error = /** @type {any} */ (e)?.message || String(e);
    }
    dlg.requestUpdate();
  }

  /** @param {Partial<Draft>} patch @param {{ keys?: boolean }} [what]  `keys`: the drawing changes with it. */
  function set(patch, { keys = false } = {}) {
    Object.assign(draft, patch);
    if (!ownName && keys) draft.name = free(view, nameFor(view, draft), id);
    dlg.requestUpdate();
    if (keys) draw();
  }

  /** @param {(value: any) => void} fn @returns {(e: Event) => void} */
  const on = (fn) => (e) => fn(/** @type {any} */ (e.currentTarget).value);
  /** @param {(checked: boolean) => void} fn @returns {(e: Event) => void} */
  const onSwitch = (fn) => (e) => fn(/** @type {any} */ (e.currentTarget).checked);
  const layouts = [
    ...mine.map((w) => ({ value: w.id, label: w.name, group: t('groupMine') })),
    ...others.map((w) => ({ value: w.id, label: w.name, group: t('groupAll') })),
  ];
  const languages = () => view.languages.map((l) => ({ value: l.tag, label: languageName(l.tag, language()) }));
  /** The language the layout goes under without a choice: where its base is, else the first. */
  const usual = () => view.languages.find((l) => l.layouts.includes(draft.base))?.tag ?? view.languages[0]?.tag ?? '';

  const form = () => {
    const base = nameOf(view, draft.base);
    // Only what is in the list can leave it; what Candela took out before still can come back.
    const listed = draft.instead || view.languages.some((l) => l.layouts.includes(draft.base));
    return html`<cd-form>
      <cd-input layout="row" label=${t('name')} help=${t('nameHelp')} maxlength=${MAX_NAME} .value=${draft.name} ?disabled=${working}
        @input=${on((name) => { ownName = !!name.trim(); set({ name }); })}></cd-input>
      <cd-select layout="row" label=${t('base')} help=${t('baseHelp')} settle="-1" .options=${layouts} .value=${draft.base} ?disabled=${working}
        @change=${on((value) => set({ base: value, letters: draft.letters === value ? null : draft.letters }, { keys: true }))}></cd-select>
      <cd-select layout="row" label=${t('letters')} help=${t('lettersHelp')} settle="-1" .value=${draft.letters ?? ''} ?disabled=${working}
        .options=${[{ value: '', label: t('lettersStay') }, ...layouts.filter((l) => l.value !== draft.base)]}
        @change=${on((value) => set({ letters: value || null }, { keys: true }))}></cd-select>
      ${drawn?.accents ? html`<cd-switch layout="row" label=${t('accents')} text=${t('accentsText')} help=${t('accentsHelp')} .checked=${draft.accents_at_once}
        ?disabled=${working} @change=${onSwitch((accents_at_once) => set({ accents_at_once }, { keys: true }))}></cd-switch>` : nothing}
      ${view.languages.length > 1 ? html`<cd-select layout="row" label=${t('language')} help=${t('languageHelp')} .options=${languages()}
        .value=${draft.language ?? usual()} ?disabled=${working} @change=${on((value) => set({ language: value }))}></cd-select>` : nothing}
      ${listed ? html`<cd-switch layout="row" label=${t('instead', { base })} text=${t('insteadText', { base })} help=${t('insteadHelp', { base })}
        .checked=${draft.instead} ?disabled=${working} @change=${onSwitch((instead) => set({ instead }))}></cd-switch>` : nothing}
    </cd-form>`;
  };

  /** How many keys type something else than in the layout it is made from. */
  const changes = () => drawn?.keys.filter((k) => k.changed).length ?? 0;

  const board = () => {
    const n = changes();
    return html`<cd-section level="3" heading=${t('keys')} help=${t('keysText')}>
      <cd-keyboard label=${t('keys')} shape=${shape} .keys=${drawn?.keys ?? []} ?disabled=${working}
        @swap=${(/** @type {CustomEvent} */ e) => set({ swaps: swapped(draft.swaps, e.detail.a, e.detail.b) }, { keys: true })}></cd-keyboard>
      <cd-toolbar text=${drawn ? (n ? t('changed', { n, base: nameOf(view, draft.base) }) : t('nothingChanged')) : t('loading')}>
        ${draft.swaps.length ? html`<cd-button small ghost icon="undo" label=${t('undo')} ?disabled=${working}
            @click=${() => set({ swaps: draft.swaps.slice(0, -1) }, { keys: true })}></cd-button>
          <cd-button small ghost label=${t('putBack')} ?disabled=${working} @click=${() => set({ swaps: [] }, { keys: true })}></cd-button>` : nothing}
        <cd-segmented end small hide-label label=${t('shape')} .value=${shape}
          .options=${[{ value: 'iso', label: t('shapeIso') }, { value: 'ansi', label: t('shapeAnsi') }]}
          @change=${on((value) => { shape = value; storage.set('keyboard.shape', value); dlg.requestUpdate(); })}></cd-segmented>
      </cd-toolbar>
    </cd-section>`;
  };

  const body = () => html`<cd-stack gap="l">
    ${form()}
    ${board()}
    ${error ? html`<cd-note tone="bad" live text=${error}></cd-note>` : nothing}
    ${working ? html`<cd-note live text=${asksText()}></cd-note>` : nothing}
  </cd-stack>`;

  const footer = () => html`${id ? html`<cd-button class="left" ghost icon="trash" label=${t('remove')} ?disabled=${working} @click=${() => remove()}></cd-button>` : nothing}
    <cd-button label=${working ? t('close') : t('cancel')} @click=${() => dlg.tryClose()}></cd-button>
    <cd-button primary label=${t('save')} busy-label=${t('saving')} ?busy=${working} ?disabled=${!draft.name.trim() || !changes()} @click=${() => save()}></cd-button>`;

  const dlg = openDialog({
    heading: layout?.name ?? t('title'),
    wide: true,
    body,
    footer,
    unsaved: () => (!working && JSON.stringify(draft) !== saved ? (layout ? t('unsavedChange', { name: layout.name }) : t('unsavedNew')) : null),
  });
  draw();

  /**
   * Runs a change; the dialog closes when it went through, else says why not.
   * @param {() => Promise<View>} change @param {(why: string, view: View) => void} ended
   */
  async function run(change, ended) {
    working = true;
    error = '';
    dlg.requestUpdate();
    try {
      const now = await change();
      onView(now);
      view = now;
      ended(trouble(now.result, true), now);
    } catch (e) {
      error = /** @type {any} */ (e)?.message || String(e);
    } finally {
      working = false;
      dlg.requestUpdate();
    }
  }

  function save() {
    const out = { ...draft, name: draft.name.trim() };
    return run(
      () => (id ? api.put(`/api/keyboard/layouts/${enc(id)}`, out, { timeout: TIMEOUT }) : api.post('/api/keyboard/layouts', out, { timeout: TIMEOUT })),
      (why, now) => {
        // The settings have it now, also when Windows doesn't.
        id = now.result?.id ?? id;
        saved = JSON.stringify(draft);
        if (why && dlg.open) { error = why; return; }
        toast(why || addedText(out.name), why ? { kind: 'warn', timeout: 9000 } : { kind: 'ok', timeout: 6000 });
        dlg.close();
      },
    );
  }

  async function remove() {
    const l = view.layouts.find((x) => x.id === id);
    if (!id || !l) return;
    const ok = await confirmDialog({
      heading: t('removeHeading', { name: l.name }),
      message: l.instead ? t('removeBack', { base: nameOf(view, l.base) }) : t('removeText'),
      confirm: t('remove'),
    });
    if (!ok) return;
    await run(
      () => api.del(`/api/keyboard/layouts/${enc(/** @type {string} */ (id))}`, { timeout: TIMEOUT }),
      (_, now) => {
        const why = trouble(now.result);
        // Out of the user's list, though another account keeps it on the PC.
        const gone = !why || now.result?.code === 'still_used';
        if (!gone && dlg.open) { error = why; return; }
        toast(why || t('removed', { name: l.name }), why ? { kind: 'warn', timeout: 9000 } : { kind: 'ok', timeout: 3000 });
        saved = JSON.stringify(draft);
        dlg.close();
      },
    );
  }
}
