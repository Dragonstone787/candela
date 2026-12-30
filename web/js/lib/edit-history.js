// @ts-check
// Undo and redo for an editor that saves as you go (no DOM): snapshots of what
// it edits, taken after each change. Changes that come in quick succession (a
// slider dragged, a name typed) or while a pointer is held down make one step.

/**
 * @template T
 * @typedef {{ state: string, extra: T }} Step  A snapshot (JSON) and what goes with it (the selection).
 */

/**
 * The history of one thing being edited. `record(state, extra)` after every
 * change (the same state twice is one step), `outside(state, extra)` after one
 * made elsewhere; `undo()` and `redo()` give the step to show, or null.
 * `reset(state)` starts again (another thing loaded).
 * @template T
 * @param {{ limit?: number, mergeMs?: number, now?: () => number }} [opts]
 */
export function editHistory({ limit = 100, mergeMs = 700, now = () => Date.now() } = {}) {
  /** @type {Step<T>[]} */
  let past = [];
  /** @type {Step<T>[]} */
  let future = [];
  /** @type {Step<T> | null} */
  let current = null;
  let lastAt = -Infinity;
  /** While true (a pointer held down), changes join the step under way. */
  let holding = false;
  /** The next change starts a step of its own, however soon it comes. */
  let cut = true;

  const history = {
    /** Starts over from `state`: nothing to undo or redo. @param {string} state @param {T} extra */
    reset(state, extra) {
      past = [];
      future = [];
      current = { state, extra };
      lastAt = -Infinity;
      cut = true;
    },
    /**
     * Records the state after a change. Returns whether it made a new step.
     * @param {string} state @param {T} extra
     */
    record(state, extra) {
      if (!current) { current = { state, extra }; return false; }
      if (state === current.state) { current.extra = extra; return false; }
      const t = now();
      const join = !cut && (holding || t - lastAt < mergeMs);
      lastAt = t;
      cut = false;
      if (join && past.length) {
        current = { state, extra };
        future = [];
        return false;
      }
      past.push(current);
      if (past.length > limit) past.shift();
      future = [];
      current = { state, extra };
      return true;
    },
    /**
     * The state as another part changed it (a value, a picture, the JSON, another
     * layout): a step of its own, never joined to the steps before or after it.
     * When `same(present, state)` says it is the present state as it came back
     * (with fields filled in where it was saved), it takes its place without a
     * step. Returns whether it made one.
     * @param {string} state @param {T} extra @param {(present: string, state: string) => boolean} [same]
     */
    outside(state, extra, same) {
      if (!current || state === current.state) return false;
      if (same?.(current.state, state)) { current = { state, extra: current.extra }; return false; }
      cut = true;
      const made = history.record(state, extra);
      cut = true;
      return made;
    },
    /** The next change is a step of its own (after an undo, a toolbar action). */
    cut() { cut = true; },
    /** A pointer is held down (true) or let go: changes meanwhile make one step. @param {boolean} v */
    hold(v) {
      // A new hold starts a step of its own; what it changes joins that step.
      if (v && !holding) cut = true;
      holding = v;
      if (!v) lastAt = now();
    },
    /** Takes the last step back: the step to show, or null. */
    undo() {
      const prev = past.pop();
      if (!prev || !current) return null;
      future.push(current);
      current = prev;
      cut = true;
      return prev;
    },
    /** Does the step taken back again: the step to show, or null. */
    redo() {
      const next = future.pop();
      if (!next || !current) return null;
      past.push(current);
      current = next;
      cut = true;
      return next;
    },
    /** Whether a pointer is held down. */
    get holding() { return holding; },
    get canUndo() { return past.length > 0; },
    get canRedo() { return future.length > 0; },
    /** How many steps can be taken back. */
    get depth() { return past.length; },
  };
  return history;
}
