// A page about one thing the program does: the program itself, open at that place, and a few facts. The texts are in ../features.mjs.
import { esc, pages } from '../lib.mjs';
import { FEATURES } from '../features.mjs';
import { titleOf } from './layout.mjs';
import { t } from '../i18n.mjs';

const guides = pages();

/** The program in the page (static/site.js), with buttons for the places it can show. `tabs`: [address, name, what to do there]. */
export function program(tabs, { cls = '', picture = '' } = {}) {
  const says = tabs.some((x) => x[2]) ? `<div class="says" aria-live="polite">${tabs.map(([, , s], i) => `<p${i ? '' : ' data-on'}>${t(s)}</p>`).join('')}</div>` : '';
  return `<div class="go-to"><div class="tabs">${tabs.length > 1 ? tabs.map(([id, n], i) => `<button type="button" data-page="${id}" aria-pressed="${!i}">${t(n)}</button>`).join('') : `<span data-page="${tabs[0][0]}"></span>`}</div><button type="button" class="tool" data-over>${t('Start over')}</button><a href="~/demo/#/${tabs[0][0]}" data-alone>${t('Open it on its own')}</a></div>
    ${says}<div class="app ${cls}"${picture ? '' : ' data-live'}><iframe title="${t('Candela with pretend devices')}" data-src="~/demo/"></iframe>${picture || `<a class="over" href="~/demo/#/${tabs[0][0]}" data-alone aria-label="${t('Open it on its own')}"></a>`}</div>`;
}

/** The names of all features in a row, above each of their pages. */
const kinds = (now) => `<nav class="feats" aria-label="${t('Features')}"><ul>${FEATURES.map((f) => `<li><a href="~/${f.id}/"${f.id === now ? ' aria-current="page"' : ''}>${t(f.name)}</a></li>`).join('')}</ul></nav>`;

export function feature(f) {
  const facts = `<section class="facts"><dl>${f.facts.map(([n, s]) => `<div><dt>${t(n)}</dt><dd>${t(s)}</dd></div>`).join('')}</dl></section>`;
  const more = `<section class="more"><div><h2>${t('Good to know')}</h2><p>${t(f.limit)}</p></div><div><h2>${t('In the documentation')}</h2><ul>${f.guide.map((id) => { const p = guides.find((x) => x.url === `docs/${id}/`); if (!p) throw new Error(`site/features.mjs: ${f.id} names the page ${id}, which isn't there`); return `<li><a href="~/${p.url}">${esc(titleOf(p))}</a></li>`; }).join('')}</ul></div></section>`;
  return `${kinds(f.id)}
<article class="room${f.phone ? ' with-phone' : ''}">
  <header><h1>${t(f.name)}</h1><p>${t(f.lead)}</p></header>
  <div class="live">${program(f.tabs, { cls: f.phone ? 'phone' : '' })}</div>
  ${facts}${more}
</article>`;
}
