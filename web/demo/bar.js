// @ts-check
// The strip along the top that says this is a demo, with the way to the download and
// the source, and "Start over" once something was changed.

import { DISCORD, PUBLIC, SOURCE } from './public.js';
import { startOver } from './state.js';
import { words } from './words.js';

/** @param {string} name */
function icon(name) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg'), use = document.createElementNS('http://www.w3.org/2000/svg', 'use');
  svg.setAttribute('class', 'i');
  svg.setAttribute('aria-hidden', 'true');
  use.setAttribute('href', `#i-${name}`);
  svg.append(use);
  return svg;
}

/** @param {string} tag @param {string} name @param {string} label @param {string} [help] */
function item(tag, name, label, help) {
  const el = document.createElement(tag), text = document.createElement('span');
  text.textContent = label;
  el.append(icon(name), text);
  el.className = `demo-bar-${name}`;
  el.title = help ?? label;
  el.setAttribute('aria-label', label);
  return el;
}

/** Puts the bar at the top of the page. Returns what shows "Start over". */
export function showBar() {
  const t = words(), bar = document.createElement('aside'), say = document.createElement('span');
  bar.className = 'demo-bar';
  say.className = 'demo-bar-text';
  bar.setAttribute('aria-label', t.demo);
  say.textContent = t.demo;
  const again = /** @type {HTMLButtonElement} */ (item('button', 'reset', t.startOver, t.startOverHelp));
  again.type = 'button';
  again.hidden = true;
  again.addEventListener('click', () => {
    startOver(localStorage);
    history.replaceState(null, '', location.pathname);
    location.reload();
  });
  const links = (PUBLIC ? [['external', t.source, SOURCE], ['download', t.download, `${SOURCE}/releases/latest`]] : []).map(([name, label, href]) => {
    const a = /** @type {HTMLAnchorElement} */ (item('a', name, label));
    a.href = href;
    a.target = '_blank';
    a.rel = 'noopener noreferrer';
    return a;
  });
  bar.append(say, again, ...links);
  document.body.prepend(bar);
  // The program's own links to its repository: until that is public, Discord is the place to ask.
  if (!PUBLIC) document.addEventListener('click', (e) => { for (const a of e.composedPath()) if (a instanceof HTMLAnchorElement && a.href.startsWith(SOURCE)) a.href = DISCORD; }, true);
  return () => { again.hidden = false; };
}
