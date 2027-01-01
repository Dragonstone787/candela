// @ts-check
// Hand back (docs/develop/website.md, "The pages"): Candela lets go of a device, or a
// screen of its own, with everything on the same hardware, until it is taken
// back, or always: then what goes is turned off too, which is saved (the Use
// switch is the one saved "left to another program"; Take back turns it on
// again). The dialog says what goes with it and what its fans do meanwhile, from
// the plan (`GET …/hand_back`). The header's Hand back and Take back
// (devices.js) and the list's Take back (devices/list.js) call these, and the
// Settings tab's "Other lighting programs" card calls setHandTo.

import { enc, isObj } from '../../lib/util.js';
import { sentenceCase } from '../../lib/format.js';
import { formatList, messages } from '../../lib/i18n.js';
import { handBackPlan, membersOf } from '../../lib/devices.js';
import { api, btn, emit, h, loadDevices, LONG_TIMEOUT, reportError, toast } from '../../core.js';
import { loadLcds } from '../../data.js';
import { openDialog } from '../../kit/dialog.js';
import { note, segmented } from '../../ui.js';
import { refreshStatus } from '../../shell.js';

const tr = messages('devices.handback', {
  handBackText: 'Candela lets go: the device’s own lighting, or its maker’s app, takes over until you take it back.',
  until: 'Not saved: it lasts until you take it back or Candela restarts.',
  always: 'Saved: Candela turns it off, and what goes with it, so it stays with the other program after a restart. Take it back, or turn it on, to drive it again.',
  cancel: 'Cancel',
  handBack: 'Hand back',
  howLong: 'How long',
  untilOption: 'Until I take it back',
  alwaysOption: 'Always',
  ask: 'Hand back {name}?',
  others: { one: 'On the same hardware, so it goes too:', other: 'On the same hardware, so they go too:' },
  meanwhile: 'While it is handed back:',
  stays: 'Some of these fans stay at one speed, and nothing else changes it, until you take the device back. Hand it back only if that is fine.',
  failed: 'Couldn\'t hand {name} back',
  doneOff: 'Handed back and turned off: {names}',
  done: 'Handed back: {names}',
  takeFailed: 'Couldn\'t take {name} back',
  taken: 'Taken back: {names}',
  anotherProgram: 'another program',
  handToFailed: 'Couldn\'t save what {name} does while {app} runs',
  handTo: 'Hand it to {app}',
  handToAsk: 'Hand {name} to {app} while it runs?',
  handToText: 'Whenever {app} runs, Candela lets go of {name}.',
  handToTextOthers: 'Whenever {app} runs, Candela lets go of {name} and {others}.',
  handToMeanwhile: 'Meanwhile:',
  handToStays: 'Some of these fans stay at one speed, and nothing else changes it, until the program closes. Choose this only if that is fine.',
});

/** What handing back does, in a sentence (the button's title, the dialog's first line). */
export const HAND_BACK = tr('handBackText');

/** @typedef {{ kind: 'device' | 'screen', id: string, name: string }} HandBackTarget */

/** @param {HandBackTarget} t */
const pathOf = (t) => `/api/${t.kind === 'screen' ? 'lcds' : 'devices'}/${enc(t.id)}`;

/** Reloads what a hand-back or take-back changed, for the list and the pages that show it. */
async function done() {
  await Promise.all([loadDevices(true).catch(() => null), loadLcds(true).catch(() => null)]);
  refreshStatus();
  emit('handback');
}

/** What each "How long" says. */
const HOW_LONG = {
  until: tr('until'),
  always: tr('always'),
};

/**
 * A sentence with the list it introduces.
 * @param {string} text
 * @param {string[]} items
 */
const listPart = (text, items) => h('div', {}, h('p', {}, text), h('ul', { class: 'hb-list' }, items.map((x) => h('li', {}, x))));

/**
 * The hand-back dialog: what goes with it and what its fans do meanwhile, from the
 * plan, and for how long. Resolves with `{always}` when the user hands it back,
 * else false.
 * @param {HandBackTarget} t
 * @param {Record<string, any>} plan
 * @param {boolean} [always]  The choice to start with (asked again after a 409).
 * @returns {Promise<false | { always: boolean }>}
 */
function handBackDialog(t, plan, always = false) {
  const p = handBackPlan(plan);
  return new Promise((resolve) => {
    let forGood = always;
    /** @param {boolean} v */
    const answer = (v) => { resolve(v ? { always: forGood } : false); dlg.close(); };
    const cancel = btn(tr('cancel'), () => answer(false));
    const ok = btn(tr('handBack'), () => answer(true), { primary: true });
    const howText = h('p', { class: 'help', 'data-part': 'how-long-help' }, forGood ? HOW_LONG.always : HOW_LONG.until);
    const howLong = segmented({
      label: tr('howLong'),
      cls: 'hb-how-long',
      value: forGood ? 'always' : 'until',
      options: [{ value: 'until', label: tr('untilOption') }, { value: 'always', label: tr('alwaysOption') }],
      onChange: (/** @type {string} */ v) => { forGood = v === 'always'; howText.textContent = forGood ? HOW_LONG.always : HOW_LONG.until; },
    });
    cancel.autofocus = true;
    const dlg = openDialog({
      heading: tr('ask', { name: t.name }),
      body: h('div', { class: 'stack' },
        h('p', { class: 'dlg-text' }, HAND_BACK),
        p.others.length ? listPart(tr('others', { n: p.others.length }), p.others.map((m) => m.name)) : null,
        p.fans.length || p.following.length ? listPart(tr('meanwhile'), [...p.fans.map((f) => f.text), ...p.following]) : null,
        p.notes.length ? note(p.notes.map((n) => h('p', {}, n)), 'info') : null,
        p.confirm ? note(tr('stays'), 'warn') : null,
        h('div', { class: 'dlg-part' }, howLong, howText)),
      footer: [cancel, ok],
      onClose: () => resolve(false),
    });
  });
}

/**
 * Asks, then hands a device or a screen back with everything on its hardware.
 * `busy` shows the button pressed as busy (not while the dialog is open).
 * @param {HandBackTarget} t
 * @param {(on: boolean) => void} busy
 */
export async function handBack(t, busy) {
  let plan;
  busy(true);
  try { plan = await api.get(`${pathOf(t)}/hand_back`); } catch (e) {
    reportError(e, tr('failed', { name: t.name }));
    return;
  } finally { busy(false); }
  // Asked again when the plan changed meanwhile (a fan now needs the confirmation).
  let always = false;
  for (let tries = 0; tries < 2; tries++) {
    const choice = isObj(plan) ? await handBackDialog(t, plan, always) : false;
    if (!choice) return;
    always = choice.always;
    const confirm = handBackPlan(plan).confirm;
    busy(true);
    try {
      const r = await api.post(`${pathOf(t)}/hand_back`, always ? { confirm, always } : { confirm }, { timeout: LONG_TIMEOUT });
      const went = membersOf(r?.together).map((m) => m.name);
      const names = formatList(went.length ? went : [t.name]);
      toast(always ? tr('doneOff', { names }) : tr('done', { names }), { kind: 'ok' });
      for (const n of Array.isArray(r?.notes) ? r.notes : []) toast(sentenceCase(String(n)), { kind: 'warn' });
    } catch (e) {
      const err = /** @type {any} */ (e);
      if (err?.status === 409 && err.data?.needs_confirm) { plan = err.data; continue; }
      reportError(e, tr('failed', { name: t.name }));
      return;
    } finally { busy(false); }
    await done();
    return;
  }
}

/**
 * Takes a device or a screen back, with what went with it: Candela opens them
 * again as if just found.
 * @param {HandBackTarget} t
 * @param {(on: boolean) => void} busy
 */
export async function takeBack(t, busy) {
  let r;
  busy(true);
  try { r = await api.post(`${pathOf(t)}/take_back`, undefined, { timeout: LONG_TIMEOUT }); } catch (e) {
    reportError(e, tr('takeFailed', { name: t.name }));
    return;
  } finally { busy(false); }
  const names = membersOf(r?.taken_back).map((m) => m.name);
  toast(tr('taken', { names: formatList(names.length ? names : [t.name]) }), { kind: 'ok' });
  for (const n of Array.isArray(r?.notes) ? r.notes : []) toast(sentenceCase(String(n)), { kind: 'warn' });
  // After the button is back to normal (and has the focus again), so whatever
  // takes its place can take the focus over.
  await done();
}

/**
 * Saves what a device does while another lighting program runs (`PUT
 * /api/devices/{id}/hand_to`): `app` '' keeps it with Candela; `parts` leaves only
 * those sticks to the program. When a fan would stay at a speed, asks first.
 * Resolves with the device as the service shows it now, or null.
 * @param {{ id: string, name: string }} d
 * @param {{ app: string, parts?: string[] }} choice
 * @returns {Promise<Record<string, any> | null>}
 */
export async function setHandTo(d, choice) {
  const body = { app: choice.app || null, parts: choice.parts || [], confirm: false };
  for (let tries = 0; tries < 2; tries++) {
    try {
      const r = await api.put(`/api/devices/${enc(d.id)}/hand_to`, body, { timeout: LONG_TIMEOUT });
      await done();
      return isObj(r) ? r : null;
    } catch (e) {
      const err = /** @type {any} */ (e);
      if (err?.status === 409 && err.data?.needs_confirm && !body.confirm) {
        const p = handBackPlan(err.data);
        const ok = await confirmFans(d, choice.app, p);
        if (!ok) return null;
        body.confirm = true;
        continue;
      }
      reportError(e, tr('handToFailed', { name: d.name, app: choice.app || tr('anotherProgram') }));
      return null;
    }
  }
  return null;
}

/**
 * Asks before a device whose fans would stay at a speed goes to a program.
 * @param {{ name: string }} d
 * @param {string} app
 * @param {ReturnType<typeof handBackPlan>} p
 * @returns {Promise<boolean>}
 */
function confirmFans(d, app, p) {
  return new Promise((resolve) => {
    /** @param {boolean} v */
    const answer = (v) => { resolve(v); dlg.close(); };
    const cancel = btn(tr('cancel'), () => answer(false));
    const ok = btn(tr('handTo', { app }), () => answer(true), { primary: true });
    cancel.autofocus = true;
    const dlg = openDialog({
      heading: tr('handToAsk', { name: d.name, app }),
      body: h('div', { class: 'stack' },
        h('p', { class: 'dlg-text' }, p.others.length ? tr('handToTextOthers', { app, name: d.name, others: formatList(p.others.map((m) => m.name)) }) : tr('handToText', { app, name: d.name })),
        listPart(tr('handToMeanwhile'), [...p.fans.map((f) => f.text), ...p.following]),
        note(tr('handToStays'), 'warn')),
      footer: [cancel, ok],
      onClose: () => resolve(false),
    });
  });
}
