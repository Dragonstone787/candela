// @ts-check
// The capture page's company in the demo: a small pretend maker's app for a pretend fan hub, and a
// guide that says what to do next, from recording what the app sends to handing it in. What to do is
// read from what is there, not counted, so doing things in another order doesn't confuse it.

import { words } from './words.js';

/** @typedef {import('./service.js').DemoService} DemoService */
const ON = /^#\/(modules\/extensions\/)?capture(\/([^/?]+))?/;
const COLOURS = ['#ff0000', '#00ff00', '#0000ff', '#ffffff', '#ff8000'];
/** The steps in their usual order. */
const ORDER = ['pick', 'open', 'first', 'change', 'second', 'change2', 'stop', 'look', 'attach', 'submit'];

/** @param {string} tag @param {Record<string, any>} [props] @param {...(Node | string)} kids */
function el(tag, props = {}, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) if (k.startsWith('on')) e.addEventListener(k.slice(2), v); else if (k in e && k !== 'list') /** @type {any} */ (e)[k] = v; else e.setAttribute(k, String(v));
  e.append(...kids);
  return e;
}

/** The hub's fan: seven blades and a ring of twelve LEDs. */
function fan() {
  const s = (/** @type {string} */ tag, /** @type {Record<string, any>} */ a, /** @type {Element[]} */ ...kids) => { const e = document.createElementNS('http://www.w3.org/2000/svg', tag); for (const [k, v] of Object.entries(a)) e.setAttribute(k, String(v)); e.append(...kids); return e; };
  const turn = (/** @type {number} */ n, /** @type {number} */ of) => `rotate(${(360 / of) * n})`;
  return /** @type {SVGElement} */ (s('svg', { viewBox: '-60 -60 120 120', class: 'demo-fan', 'aria-hidden': 'true' },
    s('rect', { x: -58, y: -58, width: 116, height: 116, rx: 7, class: 'frame' }), s('circle', { r: 54, class: 'hole' }),
    s('g', { class: 'blades' }, ...Array.from({ length: 7 }, (_, i) => s('path', { d: 'M4 -13 C16 -22 20 -34 11 -43 C-2 -41 -9 -29 -7 -12 Z', transform: turn(i, 7) })), s('circle', { r: 14 })),
    ...Array.from({ length: 12 }, (_, i) => s('rect', { x: -7, y: -53.5, width: 14, height: 5, rx: 2, class: 'led', transform: turn(i, 12) }))));
}

/** Shows the app and the guide while the capture page is open. @param {DemoService} service */
export function showMaker(service) {
  const t = words().maker, c = service.capture;
  let hidden = false, sent = false, used = { colour: false, speed: false }, here = /** @type {Element | null} */ (null), said = '', timer = 0, moving = false;
  /** The pretend issue. @type {{ box: HTMLElement, file: boolean } | null} */
  let issue = null;

  /* The guide */
  const count = el('p', { className: 'demo-guide-n' }), text = el('p', { className: 'demo-guide-text', ariaLive: 'polite' });
  const help = /** @type {HTMLButtonElement} */ (el('button', { type: 'button', className: 'demo-guide-do' }));
  const close = el('button', { type: 'button', className: 'demo-guide-x', ariaLabel: t.hide, title: t.hide, onclick: () => { hidden = true; look(); } }, '×');

  /* The maker's app */
  const picture = fan(), blades = /** @type {SVGElement} */ (picture.querySelector('.blades'));
  const swatches = COLOURS.map((colour, i) => { const b = el('button', { type: 'button', ariaLabel: t.colours[i], title: t.colours[i], onclick: () => { c.colour(colour); did('colour'); } }); b.style.backgroundColor = colour; return b; });
  const slider = /** @type {HTMLInputElement} */ (el('input', { type: 'range', min: '20', max: '100', step: '5', ariaLabel: t.fan }));
  slider.addEventListener('input', () => { moving = true; c.speed(slider.valueAsNumber); paint(); });
  slider.addEventListener('change', () => { moving = false; did('speed'); });
  const percent = el('output'), start = el('button', { type: 'button', className: 'demo-app-start', onclick: () => { c.open(true); paint(); look(); } }, fan(), el('span', {}, t.openApp));
  const app = el('div', { className: 'demo-app' }, el('div', { className: 'demo-app-title' }, t.app), el('div', { className: 'demo-app-body' }, picture,
    el('div', { className: 'demo-app-set' }, el('span', {}, t.lights), el('div', { className: 'demo-swatches' }, ...swatches)), el('label', { className: 'demo-app-set' }, el('span', {}, t.fan, ' ', percent), slider)));
  const pane = el('aside', { className: 'demo-maker', ariaLabel: t.guide, hidden: true }, el('section', { className: 'demo-guide' }, close, count, text, help), start, app);
  document.body.append(pane);

  function paint() {
    const { colour, speed, open } = c.app;
    start.hidden = open !== null;
    app.hidden = open === null;
    for (const led of picture.querySelectorAll('.led')) led.setAttribute('fill', colour);
    swatches.forEach((b, i) => b.setAttribute('aria-pressed', String(COLOURS[i] === colour)));
    slider.value = String(speed);
    percent.textContent = `${speed} %`;
    blades.style.animationDuration = `${(48 / speed).toFixed(2)}s`;
  }
  /** Something was set in the app. @param {'colour' | 'speed'} what */
  function did(what) { if (c.running?.steps.at(-1)?.end === null) used[what] = true; paint(); look(); }

  /* What is next */
  const q = (/** @type {string} */ s) => document.querySelector(s), input = () => /** @type {HTMLInputElement | null} */ (q('.cap-step-input'));
  /** @returns {[string, Element | null | undefined]} What to say, and where it is done. */
  function next() {
    const r = c.running;
    if (issue) return issue.file ? ['submit', issue.box.querySelector('.demo-issue-submit')] : ['attach', issue.box.querySelector('.demo-issue-file')];
    if (sent) return ['done', null];
    if (r) {
      if (c.app.open === null) return ['open', start];
      const step = r.steps.at(-1), done = Number(used.colour) + Number(used.speed), changed = (/** @type {import('./capture.js').Step} */ s) => r.packets.some((p) => p.t >= s.start && p.channel.startsWith('feature'));
      if (step && step.end === null && (moving || !changed(step))) return [done ? 'change2' : 'change', used.colour ? slider : swatches[0]];
      if (done < 2) return [done ? 'second' : 'first', input()?.value.trim() ? q('.cap-step-form .btn') : input()];
      return ['stop', q('.cap-counters ~ .inline .btn.primary')];
    }
    if (ON.exec(location.hash)?.[3]) return ['look', q('.page-actions .btn.primary')];
    return ['pick', q('.cap-dev input:checked') ? q('.cap-howto ~ .inline .btn.primary') : q('.cap-dev')];
  }

  function look() {
    const at = ON.test(location.hash), show = at && !hidden;
    if (!at) hidden = false;
    pane.hidden = !show;
    document.documentElement.classList.toggle('demo-guided', show);
    if (at !== timer > 0) { clearInterval(timer); timer = at ? window.setInterval(look, 300) : 0; }
    const [what, place] = show ? next() : ['', null];
    if (place !== here) { here?.classList.remove('demo-here'); here = place ?? null; }
    if (here && !here.classList.contains('demo-here')) { here.classList.add('demo-here'); inView(here); }
    if (!show) return;
    // The line about the marked byte only when there is one.
    const id = ON.exec(location.hash)?.[3], marked = what === 'look' && !!id && !!q('.cap-changes .match'), key = `${what}${marked}`;
    if (key === said) return;
    said = key;
    const example = used.colour ? t.example2 : t.example1;
    count.textContent = what === 'done' ? '' : t.count.replace('{n}', String(ORDER.indexOf(what) + 1)).replace('{all}', String(ORDER.length));
    text.textContent = (what === 'second' && used.colour ? t.say.second : t.say[what === 'change2' ? 'change' : what === 'second' ? 'first' : what]).replace('{example}', example) + (marked ? ` ${t.marked}` : '') + (what === 'look' ? ` ${t.thenSend}` : '');
    pane.dataset.step = what;
    help.hidden = !['first', 'second', 'done'].includes(what);
    help.textContent = what === 'done' ? t.again : t.fill;
    help.onclick = what === 'done' ? again : () => { const i = input(); if (i) { i.value = example; look(); } };
  }

  /** Where it is done, scrolled to when it is out of sight; only this window, never the page around it. @param {Element} e */
  function inView(e) {
    const r = e.getBoundingClientRect(), low = innerWidth < 900 ? pane.getBoundingClientRect().top : innerHeight;
    if (pane.contains(e) || issue?.box.contains(e) || (r.top > 100 && r.bottom < low - 12)) return;
    scrollTo({ top: scrollY + r.top - (100 + low) / 2 + r.height / 2, behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
  }

  function again() {
    sent = false;
    used = { colour: false, speed: false };
    c.open(false);
    Object.assign(c.app, { colour: '#0000ff', speed: 30 });
    location.hash = '#/capture';
    paint();
    look();
  }

  /* The issue: what "Send to the developers" opens on GitHub */
  /** @param {string} address */
  function openIssue(address) {
    const { searchParams } = new URL(address), name = `${ON.exec(location.hash)?.[3] ?? 'capture'}.candela-capture.json`;
    const shut = () => { issue?.box.remove(); issue = null; look(); };
    const drop = el('div', { className: 'demo-issue-drop' }, t.issue.drop), submit = /** @type {HTMLButtonElement} */ (el('button', { type: 'button', className: 'btn primary demo-issue-submit', disabled: true, onclick: () => { sent = true; shut(); } }, t.issue.submit));
    const attach = () => { if (!issue) return; issue.file = true; drop.replaceChildren(file); file.draggable = false; submit.disabled = false; look(); submit.focus(); };
    const file = /** @type {HTMLButtonElement} */ (el('button', { type: 'button', className: 'demo-issue-file', draggable: true, onclick: attach, ondragstart: (/** @type {DragEvent} */ e) => e.dataTransfer?.setData('text/plain', name) }, name));
    drop.addEventListener('dragover', (e) => { e.preventDefault(); drop.classList.add('over'); });
    drop.addEventListener('dragleave', () => drop.classList.remove('over'));
    drop.addEventListener('drop', (e) => { e.preventDefault(); drop.classList.remove('over'); attach(); });
    const box = el('div', { className: 'demo-issue', role: 'dialog', ariaLabel: t.issue.title, onkeydown: (/** @type {KeyboardEvent} */ e) => { if (e.key === 'Escape') shut(); } }, el('div', { className: 'demo-issue-card' },
      el('h2', {}, t.issue.title), el('p', {}, t.issue.pretend),
      el('input', { type: 'text', readOnly: true, value: searchParams.get('title') ?? '', ariaLabel: t.issue.heading }), el('textarea', { readOnly: true, value: searchParams.get('body') ?? '', ariaLabel: t.issue.body, spellcheck: false }),
      drop, el('p', { className: 'demo-issue-downloads' }, t.issue.downloads, ' ', file), el('div', { className: 'demo-issue-end' }, el('button', { type: 'button', className: 'btn', onclick: shut }, t.issue.cancel), submit)));
    issue = { box, file: false };
    document.body.append(box);
    file.focus();
    look();
  }

  const open = window.open.bind(window);
  window.open = (/** @type {any} */ url, ...rest) => { if (!/^https:\/\/github\.com\/[^/]+\/[^/]+\/issues\/new\?/.test(String(url))) return open(url, ...rest); openIssue(String(url)); return null; };
  addEventListener('hashchange', () => { if (sent && ON.exec(location.hash)?.[3] === undefined) sent = false; look(); });
  document.addEventListener('input', () => { if (here) look(); });
  paint();
  look();
}
