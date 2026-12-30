// @ts-check
/**
 * When a choice in a closed list counts.
 *
 * WebView2 (and Chromium on Linux) fire `change` at every arrow-key step
 * through a closed <select>: walking from profile 1 to 4 would switch to 2 and
 * 3 on the way, and a mouse's polling rate would be written to its memory at
 * each step. Here a step made with keys on the closed list waits: it counts
 * on Enter, when focus leaves the list, or (where the caller allows it) after
 * a pause. Escape puts the last choice that counted back. A choice made with
 * the mouse, or picked in the opened list, counts at once.
 *
 * Pure, so it is tested without a DOM; `onSelectCommit` in ui.js wires it to
 * the element.
 */

/** Keys that step through a closed list (letters do too: they jump to a match). */
const STEP_KEYS = new Set(['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Home', 'End', 'PageUp', 'PageDown']);

/**
 * 'commit': the choice counts now; 'wait': it waits for Enter, leaving or the
 * pause; 'revert': put the choice from `before` back; null: nothing to do.
 * @typedef {'commit' | 'wait' | 'revert' | null} SelectStep
 */

export function selectCommit() {
  // The last thing that acted on the list was a key stepping through it while closed.
  let keyed = false;
  let pending = false;
  let before = '';
  /** @param {SelectStep} step */
  const done = (step) => { pending = false; keyed = false; return step; };
  return {
    /** A choice made with keys that has not counted yet. */
    get pending() { return pending; },
    /** The choice that counted last, as the list showed it before the keys. */
    get before() { return before; },
    /**
     * A key went down on the list. `value` is the choice before the key acts.
     * @param {string} key
     * @param {{alt?: boolean, ctrl?: boolean, meta?: boolean}} [mods]
     * @param {string} [value]
     * @returns {SelectStep}
     */
    key(key, { alt = false, ctrl = false, meta = false } = {}, value = '') {
      if (key === 'Enter') {
        if (pending) return done('commit');
        keyed = false; // Enter opens the list; what is picked there counts.
        return null;
      }
      if (key === 'Escape') return pending ? done('revert') : null;
      if (alt || key === 'F4' || key === ' ') { keyed = false; return null; } // these open the list
      if (ctrl || meta || (!STEP_KEYS.has(key) && key.length !== 1)) return null;
      if (!pending) before = value;
      keyed = true;
      return null;
    },
    /** The mouse (or a finger) went down on the list: it is about to open. */
    pointer() { keyed = false; },
    /**
     * The list's `change` event.
     * @returns {SelectStep}
     */
    change() {
      if (!keyed) return done('commit');
      pending = true;
      return 'wait';
    },
    /**
     * Focus left the list.
     * @returns {SelectStep}
     */
    blur() { const step = pending ? 'commit' : null; done(null); return step; },
    /**
     * The pause after the last step ran out.
     * @returns {SelectStep}
     */
    settled() { return pending ? done('commit') : null; },
  };
}
