// Before the first paint: the language chosen on an earlier visit, only from the front page's plain address; the chosen
// theme, or the system's. A picture for the dark theme follows the choice too.
(() => {
  try { const l = localStorage.getItem('language'); if (l && l !== 'en' && 'start' in document.documentElement.dataset) location.replace(l.toLowerCase() + '/' + location.hash); } catch { /* no storage: English */ }
  const root = document.documentElement, dark = matchMedia('(prefers-color-scheme: dark)'); let own = null;
  try { own = localStorage.getItem('theme'); } catch { /* no storage: the system decides */ }
  const show = () => { const d = own ? own === 'dark' : dark.matches; root.dataset.theme = d ? 'dark' : 'light'; for (const s of document.querySelectorAll('source[data-dark]')) s.media = d ? 'all' : 'not all'; };
  show(); dark.addEventListener('change', show); document.addEventListener('DOMContentLoaded', show);
  window.showTheme = show;
  // The page one is on, in the list at the left of the docs: brought into view, but only when it isn't.
  window.showSide = () => { const nav = document.querySelector('.side nav'), a = nav?.querySelector('[aria-current]'); if (!a) return; const n = nav.getBoundingClientRect(), r = a.getBoundingClientRect(); if (r.top < n.top + 8 || r.bottom > n.bottom - 8) nav.scrollTop += r.top - n.top - (n.height - r.height) / 2; };
  window.switchTheme = () => { own = root.dataset.theme === 'dark' ? 'light' : 'dark'; try { localStorage.setItem('theme', own); } catch { /* for this page only */ } show(); };
})();
