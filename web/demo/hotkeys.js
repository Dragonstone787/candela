// @ts-check
// The demo's hotkeys (docs/develop/api/quick-control.md, Hotkeys): they work while the page has
// the keyboard, where Candela's work from any program.

/** @typedef {import('./service.js').DemoService} DemoService */
/** A key press as a browser tells of it. @typedef {{ code: string, ctrl: boolean, alt: boolean, shift: boolean, win: boolean }} Press */

/** Keys that type nothing, so they work without a modifier. */
const ALONE = /^(F\d+|Media\w+|Volume\w+|Pause|ScrollLock|PrintScreen)$/;

/** A key press's name, "Ctrl+Alt+L"; null for a key nobody knows. @param {DemoService} s @param {Press} e */
export function keyOf(s, e) {
  const key = s.recorded['/api/keyboards'].is.keys[e.code]?.key;
  return key ? `${e.ctrl ? 'Ctrl+' : ''}${e.alt ? 'Alt+' : ''}${e.shift ? 'Shift+' : ''}${e.win ? 'Win+' : ''}${key}` : null;
}

/** `GET /api/hotkeys`. @param {DemoService} s */
export function hotkeys(s) {
  const { list, note } = s.state.hotkeys, { hotkey, enabled } = s.state.osd, actions = s.recorded['/api/quick/actions'].is.actions;
  return {
    supported: true, note,
    hotkeys: list.map((/** @type {any} */ h, /** @type {number} */ i) => {
      const about = actions.find((/** @type {any} */ a) => a.id === h.do.action), what = h.do.name ?? h.do.preset ?? (h.do.value !== undefined ? `${Math.round(h.do.value * 100)} %` : null);
      const before = list.slice(0, i).some((/** @type {any} */ x) => x.on && x.key === h.key), gone = h.do.action === 'profile' && !s.state.profiles[h.do.name];
      return { sign: null, types: [], last: s.pressed.get(h.id) ?? null, ...h, name: `${about?.name ?? h.do.action}${what ? `: ${what}` : ''}`, what, state: !h.on ? 'off' : gone ? 'gone' : before ? 'same_key' : 'works' };
    }),
    display: { key: hotkey, sign: null, on: enabled, state: enabled ? 'works' : 'off' },
  };
}

/** `POST /api/hotkeys/check`. @param {DemoService} s @param {any} body */
export function check(s, { except, ...press }) {
  const key = press.key ?? keyOf(s, press), last = key?.split('+').at(-1) ?? '', mods = key ? key.slice(0, key.length - last.length) : '';
  const problem = !key ? 'unknown' : last === 'F12' ? 'debugger' : /^(Alt\+(Tab|F4)|Ctrl\+Alt\+Delete|Win\+L)$/.test(key) ? 'windows' : !/Ctrl|Alt|Win/.test(mods) && !ALONE.test(last) ? (/^\w$|^Oem|^Numpad|Space|Comma|Period|Plus|Minus/.test(last) ? 'types' : mods ? null : 'alone') : null;
  const all = hotkeys(s), used = all.hotkeys.find((/** @type {any} */ h) => h.key === key && h.id !== except);
  return {
    key, sign: null, problem, types: [], taken: false, heard: null, common: /^Ctrl\+[ACVXZSP]$/.test(key ?? ''),
    used_by: used ? { id: used.id, do: used.do, name: used.name, what: used.what } : key && key === all.display.key && except !== 'osd' ? { id: 'osd', do: null, name: 'On-screen display', what: null } : null,
  };
}

/** Adds, changes or removes one. @param {DemoService} s @param {string | null} id @param {any} body  Null: away with it. */
export function setHotkey(s, id, body) {
  const { list } = s.state.hotkeys, old = list.find((/** @type {any} */ h) => h.id === id);
  if (id !== null && !old) throw s.refuse(404, 'there is no such hotkey');
  if (body === null) s.state.hotkeys.list = list.filter((/** @type {any} */ h) => h !== old);
  else {
    const { replace, ...fields } = body, next = { id: old?.id ?? `k${1 + Math.max(0, ...list.map((/** @type {any} */ h) => Number(h.id.slice(1))))}`, on: true, ...old, ...fields };
    if (body.key) {
      const { problem, used_by: used } = check(s, { key: next.key, except: next.id });
      if (problem) throw s.refuse(400, `${next.key} can’t be a hotkey`);
      if (used && !replace) throw s.refuse(409, `${used.name} has ${next.key} already`);
      if (used?.id === 'osd') s.state.osd.hotkey = '';
      else if (used) s.state.hotkeys.list = list.filter((/** @type {any} */ h) => h.id !== used.id);
    }
    s.state.hotkeys.list = old ? s.state.hotkeys.list.map((/** @type {any} */ h) => (h === old ? next : h)) : [...s.state.hotkeys.list, next];
  }
  s.changed();
  return hotkeys(s);
}

/** A key was pressed in the page: whether it is a hotkey. @param {DemoService} s @param {Press} press */
export function press(s, press) {
  const key = keyOf(s, press), t = s.now(), { hotkey, enabled } = s.state.osd;
  if (!key || t < s.hotkeysRest) return false;
  if (enabled && key === hotkey) { s.osdHidden = !s.osdHidden; return true; }
  const h = hotkeys(s).hotkeys.find((/** @type {any} */ x) => x.key === key && x.state === 'works');
  if (!h) return false;
  let text = h.name, ok = true;
  try { s.quickAction(h.do); } catch (e) { text = e instanceof Error ? e.message : String(e); ok = false; }
  s.pressed.set(h.id, { at: Math.floor(t), ok, text });
  if (s.state.hotkeys.note) s.said = { text, until: t + 2 };
  return true;
}
