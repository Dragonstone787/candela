// @ts-check
// What stands on a key, by its place on the keyboard (`KeyboardEvent.code`). A
// shortcut that means a place ("BracketLeft", Ü on a German keyboard) works with
// one key on every layout; its name comes from the keyboard's layout where the
// browser says it (`navigator.keyboard.getLayoutMap()`), else from a US keyboard.

/** @type {Map<string, string> | null} */
let layout = null;
/** @type {Promise<Map<string, string> | null> | null} */
let asking = null;

/**
 * The keyboard's layout, asked once; null where the browser doesn't say.
 * @returns {Promise<Map<string, string> | null>}
 */
export function keyLayout() {
  if (!asking) {
    let ask = Promise.resolve(/** @type {any} */ (null));
    try { ask = /** @type {any} */ (navigator).keyboard?.getLayoutMap?.() ?? ask; } catch { /* not here: a frame, an old browser */ }
    asking = Promise.resolve(ask).then((m) => { layout = m instanceof Map || (m && typeof m.get === 'function') ? m : null; return layout; }, () => null);
  }
  return asking;
}

/**
 * What stands on the key at `code`, as one writes it on its cap ("Ü"), once
 * keyLayout() has answered; `us` until then and where the browser doesn't say.
 * @param {string} code @param {string} us
 */
export function keySign(code, us) {
  const sign = layout?.get(code);
  return sign ? sign.toLocaleUpperCase() : us;
}
