// @ts-check
// Lit pages in the router's registry (`PAGES.x = { title, key, mount(root, signal, rest) }`
// in core.js), so pages built on Lit and pages built with h() live side by side
// while the website moves over.

/**
 * A page that is one element. mount() puts a `<tag>` into the page's root, with
 * the rest of the address as its `route` property, and takes it out when the page
 * closes (the page's AbortSignal); leaving the page ends what the element started
 * on its `life` signal (base/element.js). A view of the same key with other details
 * (core.js, `viewKey`) only gets a new `route`.
 *
 * The element is laid out as if its children stood in the page's grid itself
 * (`.boxless`: `display: contents`), and the page's root drops the old pages'
 * width limit (`.page-kit`): a kit page fills the window, its <cd-page> frame
 * keeps the gutters.
 * @param {string} tag  A custom element, defined before the page opens.
 * @param {{ title: string, key?: (rest: string[]) => string }} opts
 */
export function litPage(tag, { title, key }) {
  return {
    title,
    key,
    /**
     * @param {HTMLElement} root
     * @param {AbortSignal} signal
     * @param {string[]} [rest]
     */
    mount(root, signal, rest = []) {
      const el = /** @type {HTMLElement & { route: string[] }} */ (document.createElement(tag));
      el.classList.add('boxless');
      root.classList.add('page-kit');
      el.route = rest;
      root.append(el);
      signal.addEventListener('abort', () => el.remove(), { once: true });
      return { update: (/** @type {string[]} */ next) => { el.route = next; } };
    },
  };
}
