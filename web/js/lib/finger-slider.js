// A finger on a slider: the browser moves the slider to the finger as it touches,
// before it knows whether the finger scrolls the page past it. What the slider
// tells (`input`, `change`) waits until the finger moves along the slider or lifts;
// when the browser takes the touch for a scroll (`pointercancel`), the slider goes
// back to where it was and tells nothing. A mouse, a pen and the keys are not
// held.

/** How far a finger moves along the slider before it is taken for a drag, in px. */
const ALONG = 8;

/**
 * Holds back what the sliders in `root` (or `root` itself, a slider) tell while a
 * finger on one may still be scrolling the page. The listeners on a slider, and on
 * what is around it, hear the events once the finger's wish is known.
 * @param {HTMLElement} root
 */
export function holdFingerInput(root) {
  /**
   * The finger on a slider, while its wish isn't known; `gone` once the page
   * scrolled, until the browser's late `change` has come.
   * @type {{ range: HTMLInputElement, id: number, at: number, value: string, a: string, b: string, input: boolean, change: boolean, gone: boolean } | null}
   */
  let held = null;
  let telling = false;
  const along = (/** @type {HTMLInputElement} */ range, /** @type {PointerEvent} */ e) => (getComputedStyle(range).writingMode.startsWith('vertical') ? e.clientY : e.clientX);
  /** The finger's wish is a drag or a tap: what was held back is told. */
  const release = () => {
    const h = held;
    held = null;
    if (!h) return;
    telling = true;
    try {
      if (h.input) h.range.dispatchEvent(new Event('input', { bubbles: true }));
      if (h.change) h.range.dispatchEvent(new Event('change', { bubbles: true }));
    } finally { telling = false; }
  };
  const mine = (/** @type {PointerEvent} */ e) => held && !held.gone && held.id === e.pointerId;
  root.addEventListener('pointerdown', (e) => {
    const range = e.target instanceof HTMLInputElement && e.target.type === 'range' && root.contains(e.target) ? e.target : null;
    held = e.pointerType === 'touch' && range && !range.disabled
      ? { range, id: e.pointerId, at: along(range, e), value: range.value, a: range.style.getPropertyValue('--a'), b: range.style.getPropertyValue('--b'), input: false, change: false, gone: false }
      : null;
  }, true);
  for (const type of /** @type {const} */ (['input', 'change'])) {
    root.addEventListener(type, (e) => {
      if (!held || telling || e.target !== held.range) return;
      e.stopImmediatePropagation();
      if (held.gone) { if (type === 'change') held = null; return; }
      held[type] = true;
    }, true);
  }
  root.addEventListener('pointermove', (e) => {
    if (mine(e) && held && Math.abs(along(held.range, e) - held.at) > ALONG) release();
  }, true);
  root.addEventListener('pointerup', (e) => { if (mine(e)) release(); }, true);
  root.addEventListener('pointercancel', (e) => {
    if (!mine(e) || !held) return;
    const { range, value, a, b } = held;
    range.value = value;
    range.style.setProperty('--a', a);
    range.style.setProperty('--b', b);
    // The browser may still say `change` when the finger lifts; a key or another press ends the wait.
    held.gone = true;
  }, true);
  root.addEventListener('keydown', () => { if (held?.gone) held = null; }, true);
}
