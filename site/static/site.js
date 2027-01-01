// What every page needs: theme, contents on a phone, tabs, copying, search, and the list of devices.
const $ = (s, el = document) => el.querySelector(s), $$ = (s, el = document) => [...el.querySelectorAll(s)];
const base = new URL(document.body.dataset.base, location).href, tongue = document.documentElement.lang, esc = (s) => s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
const load = (name) => window['CANDELA_' + name.toUpperCase()] ? Promise.resolve(window['CANDELA_' + name.toUpperCase()]) : new Promise((ok, no) => { const s = document.createElement('script'); s.src = base + name + '.js'; s.onload = () => ok(window['CANDELA_' + name.toUpperCase()]); s.onerror = no; document.head.append(s); });
// The page's texts are in its language already. Those written in the scripts come from words.js; English has none.
const say = (text, values) => (window.CANDELA_WORDS?.[text] ?? text).replace(/\{(\w+)\}/g, (m, k) => values?.[k] ?? m), count = (n) => n.toLocaleString(tongue);

$('[data-theme-switch]').addEventListener('click', () => window.switchTheme());
const menu = $('.menu'); menu?.addEventListener('click', () => { const open = document.body.classList.toggle('side-open'); menu.setAttribute('aria-expanded', open); });

// Another language: the same page there, at the same place. The front page opens in it the next time (theme.js).
const langs = $('.langs'), sections = () => $$('main > section'), PLACE = 'candela-site.place', TOP = 80;
document.addEventListener('click', (e) => { if (langs.open && !langs.contains(e.target)) langs.open = false; });
langs.addEventListener('keydown', (e) => { if (e.key === 'Escape' && langs.open) { langs.open = false; $('summary', langs).focus(); } });
for (const kind of ['click', 'auxclick']) langs.addEventListener(kind, (e) => {
  const a = e.target.closest('a'); if (!a) return; const i = sections().findLastIndex((s) => s.getBoundingClientRect().top <= TOP), r = sections()[i]?.getBoundingClientRect();
  try { localStorage.setItem('language', a.lang); sessionStorage.setItem(PLACE, JSON.stringify(r ? [i, (TOP - r.top) / r.height] : [-1, scrollY])); } catch { /* no storage: not remembered, and it opens at its top */ }
});
try {
  const [i, at] = JSON.parse(sessionStorage.getItem(PLACE)) ?? []; if (at !== undefined) sessionStorage.removeItem(PLACE);
  if (at !== undefined) { const go = () => { const r = sections()[i]?.getBoundingClientRect(); scrollTo(0, r ? r.top + scrollY + at * r.height - TOP : at); }; go(); addEventListener('load', go, { once: true }); }
} catch { /* it opens at its top */ }

// Panels lie on top of each other and only one shows, so what stands below stays where it is.
const panels = () => { for (const list of $$('[role=tablist]')) {
  const tabs = $$('[role=tab]', list), pick = (t, focus) => { for (const x of tabs) { const on = x === t; x.setAttribute('aria-selected', on); x.tabIndex = on ? 0 : -1; document.getElementById(x.getAttribute('aria-controls')).toggleAttribute('data-off', !on); } if (focus) t.focus(); };
  list.addEventListener('click', (e) => { const t = e.target.closest('[role=tab]'); if (t) { pick(t); if (t.dataset.hash) history.replaceState(history.state, '', '#' + t.dataset.hash); } });
  list.addEventListener('keydown', (e) => { const i = tabs.indexOf(document.activeElement), d = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key]; if (i >= 0 && d) { e.preventDefault(); pick(tabs[(i + d + tabs.length) % tabs.length], true); } });
  const named = () => { const t = tabs.find((x) => x.dataset.hash && '#' + x.dataset.hash === location.hash); if (t) pick(t); }; named(); addEventListener('hashchange', named);
} }; panels();

// Where one was on each page of the docs, for the way back: the browser only remembers it for pages it loaded itself.
const PLACES = 'candela-site.places'; let places = {}, entry = history.state?.entry;
try { places = JSON.parse(sessionStorage.getItem(PLACES)) || {}; } catch { /* no storage: known until this page is loaded again */ }
const enter = (url) => {
  if (!$('.frame')) { history.pushState(null, '', url); return; } const next = () => ({ entry: entry = String(Math.random()) });
  history.scrollRestoration = 'manual'; if (!entry) history.replaceState(next(), ''); places[entry] = scrollY; history.pushState(next(), '', url);
};
addEventListener('scroll', () => { if (entry) places[entry] = scrollY; }, { passive: true });
addEventListener('pagehide', () => { try { history.scrollRestoration = 'auto'; const all = Object.entries(places); if (all.length) sessionStorage.setItem(PLACES, JSON.stringify(Object.fromEntries(all.slice(-60)))); } catch { /* as above */ } });
addEventListener('pageshow', (e) => { if (e.persisted && entry) history.scrollRestoration = 'manual'; });

// A link to a place on this page goes there in a short move; the wheel, a finger or a key stops it.
let ride = 0; const calm = matchMedia('(prefers-reduced-motion: reduce)'), stop = () => { cancelAnimationFrame(ride); ride = 0; };
for (const e of ['wheel', 'touchstart', 'keydown', 'pointerdown']) addEventListener(e, stop, { passive: true });
function travel(el) {
  stop(); const from = scrollY, room = parseFloat(getComputedStyle(el).scrollMarginTop) || 0, end = () => Math.min(el.getBoundingClientRect().top + scrollY - room, document.documentElement.scrollHeight - innerHeight);
  const there = () => { ride = 0; scrollTo(0, end()); el.tabIndex = -1; el.focus({ preventScroll: true }); }; if (calm.matches) return there();
  const ms = Math.min(650, 380 + Math.abs(end() - from) * .06); let t0 = 0; const go = (now) => { t0 ||= now; const k = (now - t0) / ms; if (k >= 1) return there(); scrollTo(0, from + (end() - from) * (k < .5 ? 4 * k ** 3 : 1 - (2 - 2 * k) ** 3 / 2)); ride = requestAnimationFrame(go); }; ride = requestAnimationFrame(go);
}
document.addEventListener('click', (e) => {
  const a = e.target.closest('a[href*="#"]'); if (!a || e.button || e.ctrlKey || e.metaKey || e.shiftKey) return; const u = new URL(a.href); if (u.origin + u.pathname !== location.origin + location.pathname || !u.hash) return;
  const el = document.getElementById(decodeURIComponent(u.hash.slice(1))); if (!el) return; e.preventDefault(); box.close(); if (u.hash !== location.hash) enter(u.hash); travel(el);
});

document.addEventListener('click', async (e) => {
  const b = e.target.closest('[data-copy]'); if (!b) return; const text = $$('.l', b.closest('figure')).map((l) => l.textContent).join('\n');
  try { await navigator.clipboard.writeText(text); b.lastChild.textContent = 'Copied'; } catch { b.lastChild.textContent = "Couldn't copy"; } setTimeout(() => { b.lastChild.textContent = 'Copy'; }, 1600);
});

// Search: titles first, then headings. Everything is in one small file, nothing leaves the browser.
const box = $('dialog.search'), field = $('input', box), hits = $('ul', box);
const open = async () => { box.showModal(); field.select(); const pages = await load('index').catch(() => []); const show = () => {
  const q = field.value.trim().toLowerCase(), words = q.split(/\s+/).filter(Boolean), dev = document.body.classList.contains('at-dev') ? 1 : 0; const found = [];
  for (const [title, url, isDev, heads] of pages) { const t = title.toLowerCase(), inTitle = words.every((w) => t.includes(w)); const h = words.length ? heads.find((x) => words.every((w) => x.toLowerCase().includes(w))) : null; if (inTitle || h) found.push([(inTitle ? 0 : 2) + (isDev === dev ? 0 : 1), title, url, isDev, inTitle ? '' : h]); }
  found.sort((a, b) => a[0] - b[0]);
  hits.innerHTML = found.slice(0, 9).map(([, t, u, d, h]) => `<li><a href="${base}${u}${h ? '#' + h.toLowerCase().replace(/[^\p{L}\p{N}\s_-]/gu, '').trim().replace(/\s/g, '-') : ''}"><b>${esc(h || t)}</b><span>${h ? esc(t) : d ? say('For developers') : say('Documentation')}</span></a></li>`).join('') || `<li class="none">${esc(say('Nothing with "{q}". Try one word, such as fan or theme.', { q: field.value }))}</li>`; }; field.oninput = show; show(); };
for (const b of $$('[data-search]')) b.addEventListener('click', open);
addEventListener('keydown', (e) => { if ((e.key === '/' && !e.target.closest('input, textarea, select')) || (e.key === 'k' && (e.ctrlKey || e.metaKey))) { e.preventDefault(); if (!box.open) open(); } });
box.addEventListener('click', (e) => { if (e.target === box) box.close(); });
box.addEventListener('keydown', (e) => { if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return; const l = [field, ...$$('a', hits)], i = l.indexOf(document.activeElement); e.preventDefault(); l[(i + (e.key === 'ArrowDown' ? 1 : -1) + l.length) % l.length].focus(); });
box.addEventListener('submit', (e) => { const a = $('a', hits); e.preventDefault(); if (a) a.click(); }); $('[data-close]', box).addEventListener('click', () => box.close());

// The page moved by a wheel over the program: a mouse's steps glide as the browser's own do, a touchpad's small ones go at once.
let glide = 0, aim = 0;
function roll(dy) {
  stop(); const end = () => document.documentElement.scrollHeight - innerHeight, from = glide ? aim : scrollY; aim = Math.min(end(), Math.max(0, from + dy));
  if (calm.matches || Math.abs(dy) < 40) { cancelAnimationFrame(glide); glide = 0; scrollTo(0, aim); return; }
  if (glide) return; let last = performance.now(), at = scrollY;
  const go = (now) => { if (Math.abs(scrollY - at) > 2) { glide = 0; return; } at += (aim - at) * (1 - Math.exp(-Math.max(1, now - last) / 45)); last = now; if (Math.abs(aim - at) < .6) { glide = 0; scrollTo(0, aim); return; } scrollTo(0, at); glide = requestAnimationFrame(go); };
  glide = requestAnimationFrame(go);
}

// The row of features starts at the one this page is about, where not all of them fit.
const here = $('.feats [aria-current]'); if (here) { const row = here.closest('ul'); row.scrollLeft = here.offsetLeft - row.offsetLeft - (row.clientWidth - here.offsetWidth) / 2; }

// The program itself, loaded when it comes near. It has the page's theme. The wheel over it moves the page; only after a click
// into it does it move what lies under the pointer, as far as that goes. One turn of the wheel stays with whom it began.
// On a small screen one only looks at it (it lies under a link to itself on a page of its own), and the front page has a picture there.
const room = $('.app'), wide = matchMedia('(min-width: 861px)').matches;
if (room && (wide || room.dataset.live !== undefined)) {
  const frame = $('iframe', room), pages = $$('[data-page]'), url = frame.dataset.src, html = document.documentElement; let win = null, inside = false, shown = pages[0].dataset.page, away = false; const roomy = wide && !room.matches('.phone');
  const rests = () => away && room.dataset.ready !== undefined, told = () => win.document.dispatchEvent(new win.Event('visibilitychange'));
  const says = $$('.says p'), alone = $$('[data-alone]'), press = () => { pages.forEach((b, i) => { b.setAttribute('aria-pressed', b.dataset.page === shown); if (shown) says[i]?.toggleAttribute('data-on', b.dataset.page === shown); }); for (const a of alone) a.href = url + '#/' + (win?.location.hash.slice(2) || (shown === 'effects' ? 'lighting' : shown)); };
  // The button of a place is the one whose address the program's begins with: the longest, as Curves is a part of Cooling.
  const mark = () => { const at = decodeURIComponent(win.location.hash.slice(2)) + '/', fits = pages.map((b) => b.dataset.page).filter((p) => at.startsWith(decodeURIComponent(p) + '/')).sort((a, b) => b.length - a.length)[0] ?? ''; if (fits !== 'lighting' || shown !== 'effects') shown = fits; press(); };
  // Lighting opens on its lowest layer, with that layer's settings or with the list of all effects.
  const until = async (find) => { for (let i = 0; i < 60; i++) { const el = find(win.document); if (el) return el; await new Promise((r) => setTimeout(r, 50)); } return null; };
  const layer = async (list) => { if (!(await until((d) => d.querySelector('[data-role="change-effect"]') ?? [...d.querySelectorAll('.layers-panel li.item [data-role="main"]')].at(-1)))) return; const d = win.document; if (!d.querySelector('[data-role="change-effect"]')) [...d.querySelectorAll('.layers-panel li.item [data-role="main"]')].at(-1).click(); const choose = await until(() => d.querySelector('[data-role="change-effect"]')); if (list) choose?.click(); else { await new Promise((r) => setTimeout(r, 120)); d.querySelector('[data-role="fit"]')?.click(); } };
  const dress = () => { const system = matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light', own = html.dataset.theme; if (win.document.documentElement.dataset.theme !== own) win.fetch('/api/appearance', { method: 'PUT', body: JSON.stringify({ mode: own === system ? 'system' : own }) }); };
  frame.addEventListener('load', () => {
    win = frame.contentWindow; if (!win.location.pathname.includes('/demo/')) return; const d = win.document, strip = d.querySelector('.demo-bar'); if (strip) strip.style.display = 'none'; d.documentElement.style.setProperty('--shell-safety-h', '0px');
    // A part of the program that takes the focus or scrolls itself into view must not move the page around it.
    for (const k of ['focus', 'scrollIntoView']) { const P = win.Element.prototype[k] ? win.Element.prototype : win.HTMLElement.prototype, own = P[k]; P[k] = function (...a) { const y = scrollY; own.apply(this, a); if (scrollY !== y) scrollTo(0, y); }; }
    // Out of view it rests, as it does in a window nobody sees.
    for (const [k, f] of [['hidden', () => rests() || document.hidden], ['visibilityState', () => (rests() || document.hidden ? 'hidden' : 'visible')]]) Object.defineProperty(d, k, { get: f });
    mark(); win.addEventListener('hashchange', mark); dress(); (shown === 'effects' || (shown === 'lighting' && roomy) ? layer(shown === 'effects') : Promise.resolve()).then(() => { room.dataset.ready = ''; if (away) told(); });
    win.addEventListener('pointerdown', () => { inside = true; }, true);
    let turn = -1e9, ours = true;
    win.addEventListener('wheel', (e) => {
      if (e.ctrlKey || e.shiftKey || !e.cancelable || Math.abs(e.deltaX) > Math.abs(e.deltaY)) return; // one that can't be stopped is already moving the page
      if (e.timeStamp - turn > 250) ours = !inside || !e.composedPath().some((el) => el.nodeType === 1 && el.scrollHeight > el.clientHeight + 1 && (el === d.documentElement || /auto|scroll/.test(win.getComputedStyle(el).overflowY)) && (e.deltaY < 0 ? el.scrollTop > 0 : el.scrollTop + el.clientHeight < el.scrollHeight - 1));
      turn = e.timeStamp; if (!ours) { if (e.target.closest?.('.osdp-stage, .lt-stage')) e.stopImmediatePropagation(); return; } e.preventDefault(); e.stopImmediatePropagation(); roll(e.deltaY * (e.deltaMode === 1 ? 32 : e.deltaMode ? innerHeight : 1));
    }, { capture: true, passive: false });
  });
  room.addEventListener('mouseleave', () => { inside = false; }); new MutationObserver(() => { if (win) dress(); }).observe(html, { attributeFilter: ['data-theme'] });
  const open = (page) => { shown = page; press(); const at = '#/' + (page === 'effects' ? 'lighting' : page); if (!win) { frame.src = url + at; return; } win.location.hash = at; if (page === 'effects') layer(true); else if (page === 'lighting' && roomy) { [...win.document.querySelectorAll('.layers-panel li.item [data-role="main"]')].at(-1)?.click(); layer(false); } };
  for (const b of pages) b.addEventListener('click', () => { open(b.dataset.page); });
  $('[data-try]')?.addEventListener('click', (e) => { e.preventDefault(); open(e.target.dataset.try); $('#program').scrollIntoView(); });
  $('[data-over]').addEventListener('click', () => { if (!win) return; for (const k of Object.keys(localStorage)) if (k.startsWith('candela.')) localStorage.removeItem(k); delete room.dataset.ready; win.location.replace(new URL(url, location.href) + win.location.hash); });
  new IntersectionObserver((e, o) => { if (e.some((x) => x.isIntersecting)) { o.disconnect(); if (!frame.src) open(shown); } }, { rootMargin: '900px' }).observe(room);
  new IntersectionObserver((e) => { const now = !e.at(-1).isIntersecting; if (now === away) return; away = now; if (room.dataset.ready !== undefined) told(); }).observe(room);
}

// The list of devices, loaded when it comes near. It has eight rows, empty ones too, until all that are found are asked
// for. What Candela doesn't drive comes last.
const devices = $('.devices'), FEW = ['ASUS ROG Astral GeForce RTX 5090', 'WireView Pro II', 'Galahad II LCD lighting', 'LS100 Smart', 'DDR5 RAM', 'K70 CORE RGB', 'ROG Crosshair X870E Extreme LCD', 'Wave XLR'];
if (devices) {
  const input = $('input', devices), body = $('tbody', devices), told = $('[aria-live]', devices), more = document.createElement('button');
  more.type = 'button'; more.className = 'btn plain small all'; more.hidden = true; $('.scroll', devices).after(more);
  const start = async () => { const { kinds, does, limits, dark, rows } = await load('devices'); const text = rows.map((r) => (r[0] + ' ' + r[1] + ' ' + kinds[r[2]]).toLowerCase()); let all = false; const show = () => {
    const words = input.value.trim().toLowerCase().split(/\s+/).filter(Boolean), hit = words.length ? rows.filter((r, i) => words.every((w) => text[i].includes(w))) : FEW.map((n) => rows.find((r) => r[1].startsWith(n))).filter(Boolean);
    const found = [...hit.filter((r) => r[3][0] !== dark), ...hit.filter((r) => r[3][0] === dark)], many = words.length > 0 && found.length > 8, shown = all && many ? found.length : 8;
    body.innerHTML = Array.from({ length: shown }, (_, i) => { const r = found[i]; if (!r) return '<tr aria-hidden="true"><td>&nbsp;</td><td></td><td></td><td></td></tr>'; const name = esc(r[1].replace(r[0] + ' ', '')), works = r[3].map((f, k) => (k && tongue !== 'de' && /^\p{Lu}\p{Ll}/u.test(does[f]) ? does[f][0].toLowerCase() + does[f].slice(1) : does[f])).join(', '), limit = limits[r[5]] || ''; return `<tr><td title="${name}"><b>${esc(r[0])}</b> ${name}</td><td title="${works}"><span>${works}</span></td><td title="${limit}"><span>${limit}</span></td><td>${r[4] ? say('Tested') : r[3][0] === dark ? say('Known') : say('Experimental')}</td></tr>`; }).join('');
    more.hidden = !many || all; more.textContent = say('Show all {n}', { n: count(found.length) });
    if (words.length && !found.length) told.innerHTML = esc(say('Nothing by that name. Check the spelling.')) + ' ' + say('Or look in {a}the whole list{/a}.', { a: `<a href="${base}docs/devices-list/">` }).replace('{/a}', '</a>');
    else told.textContent = !words.length ? say('{n} models. A few of them:', { n: count(rows.length) }) : found.length === 1 ? say('1 model') : many && !all ? say('{n} models, the first 8:', { n: count(found.length) }) : say('{n} models', { n: count(found.length) }); };
    input.addEventListener('input', () => { all = false; show(); }); more.addEventListener('click', () => { all = true; show(); }); show(); };
  new IntersectionObserver((e, o) => { if (e.some((x) => x.isIntersecting)) { o.disconnect(); start(); } }, { rootMargin: '600px' }).observe(devices);
}

// The heading one is reading, in the list at the right.
let toc = [], heads = []; const current = (a, value) => (value ? a.setAttribute('aria-current', value) : a.removeAttribute('aria-current'));
const mark = () => { const k = Math.max(0, heads.findLastIndex((h) => h.getBoundingClientRect().top < 120)); toc.forEach((a, i) => current(a, i === k && 'true')); };
const follow = () => { toc = $$('.toc a'); heads = toc.map((a) => document.getElementById(decodeURIComponent(a.hash.slice(1)))).filter(Boolean); mark(); };
addEventListener('scroll', mark, { passive: true }); follow();

// From one page of the docs to the next only the text is new. The header and the list at the left stay as they are, so
// nothing flickers. A page that can't be fetched is loaded by the browser, as any link is.
if ($('.frame')) {
  const texts = new Map(); let shown = location.pathname, turn = 0, soon = 0;
  const ours = (a) => { if (!a || a.target || a.closest('.langs')) return null; const u = new URL(a.href); return (u.href.startsWith(base + 'docs/') || u.href.startsWith(base + 'dev/')) && u.pathname.endsWith('/') && !u.search ? u : null; };
  // The whole address, never the path alone: one that begins with // would name another host. What comes is put into the page, so it has to be from here.
  const here = (address) => new URL(address).origin === location.origin;
  const text = (u) => { const k = u.origin + u.pathname; if (!texts.has(k)) { const p = (here(k) ? fetch(k) : Promise.reject(new Error('another site'))).then((r) => { if (!r.ok || !here(r.url)) throw new Error(r.status); return r.text(); }); p.catch(() => texts.delete(k)); texts.set(k, p); } return texts.get(k); };
  const shut = () => { document.body.classList.remove('side-open'); menu.setAttribute('aria-expanded', 'false'); box.close(); };
  function put(page) {
    document.title = page.title; document.body.className = page.body.className; langs.open = false;
    // Links are written from where their page is, so those that stay are changed with it.
    for (const part of ['.top', '.side', '.foot']) {
      const old = $$('a', $(part)), now = $$('a', $(part, page));
      if (old.length === now.length && old.every((a, i) => a.textContent === now[i].textContent)) old.forEach((a, i) => { a.setAttribute('href', now[i].getAttribute('href')); current(a, now[i].getAttribute('aria-current')); });
      else $(part).replaceChildren(...$(part, page).childNodes);
    }
    const group = $('.side [aria-current]')?.closest('details'), list = $('.toc', page); if (group) group.open = true; window.showSide();
    $('main').replaceWith($('main', page)); $('.toc')?.remove(); if (list) $('.frame').append(list); $('.frame').classList.toggle('has-toc', !!list);
    window.showTheme(); panels(); follow();
    for (const s of $$('script[src]', page)) if (!/(^|\/)(site|theme|words)\.js$/.test(s.getAttribute('src'))) { const own = document.createElement('script'); own.src = s.getAttribute('src'); own.onload = () => own.remove(); document.body.append(own); }
  }
  async function go(u, back) {
    const me = ++turn; stop(); for (const a of $$('.side a')) current(a, a.pathname === u.pathname && 'page');
    let page; try { page = new DOMParser().parseFromString(await text(u), 'text/html'); if (!$('main', page)) throw new Error('no page'); } catch { if (me === turn) { if (back) location.reload(); else location.href = u.href; } return; }
    if (me !== turn) return; shut(); if (back) entry = history.state?.entry; else enter(u.href);
    shown = u.pathname; put(page); const at = u.hash && document.getElementById(decodeURIComponent(u.hash.slice(1)));
    if (back && places[entry] !== undefined) scrollTo(0, places[entry]); else if (at) at.scrollIntoView(); else scrollTo(0, 0);
    if (!back) { const h = at || $('main h1'); if (h) { h.tabIndex = -1; h.focus({ preventScroll: true }); } }
  }
  document.addEventListener('click', (e) => {
    if (e.defaultPrevented || e.button || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return; const u = ours(e.target.closest('a[href]')); if (!u) return;
    e.preventDefault(); if (u.pathname !== shown) go(u); else { turn++; shut(); scrollTo(0, 0); }
  });
  addEventListener('popstate', () => {
    if (location.pathname !== shown) { go(new URL(location.href), true); return; } turn++; entry = history.state?.entry; // none: an address typed in, where the browser goes by itself
    if (entry && history.scrollRestoration === 'manual' && places[entry] !== undefined) { stop(); scrollTo(0, places[entry]); }
  });
  // Fetched as soon as the pointer rests on a link or a finger touches it, so it is there at the click.
  const early = (e) => { clearTimeout(soon); const u = ours(e.target.closest?.('a[href]')); if (u && u.pathname !== shown) soon = setTimeout(() => text(u).catch(() => {}), e.type === 'pointerdown' ? 0 : 60); };
  for (const k of ['pointerover', 'pointerdown']) addEventListener(k, early, { passive: true });
}
