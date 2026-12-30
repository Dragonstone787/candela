// @ts-check
// Settings › About: Candela's licence and the licence texts of everything in it,
// the projects whose work it uses (../../lib/credits.js), and whose the names are.

import { html, nothing, repeat, signal } from '../../base/lit.js';
import { api } from '../../lib/api.js';
import { CREDITS, partsOf, THANKS } from '../../lib/credits.js';
import { messages } from '../../lib/i18n.js';
import '../../kit/display.js';
import { boardCard, opener, row } from './board.js';
import { outsideLink } from './parts.js';
import { Source } from './source.js';

const DISCORD = 'https://discord.gg/CGmvFxNQ6q';

const t = messages('settings.tab-about', {
  licence: 'Licence',
  own: 'Open source, Apache 2.0',
  texts: 'Licence texts',
  textsOf: 'Everything in Candela',
  help: 'Help',
  independent: 'Candela is an independent project, not made, endorsed or supported by any of the companies whose devices, programs or games it names. Their names and trademarks belong to them.',
  devices: 'For devices',
  sound: 'For sound and games',
  look: 'For the look',
  beside: 'In Candela for Windows',
  thanks: 'Learned from',
  loading: 'Loading…',
  failed: 'Couldn’t load the licence texts: {why}',
});

const text = (/** @type {'candela' | 'others'} */ which) => new Source(async () => String((await api.get(`/api/licences/${which}`))?.text ?? ''));
const own = text('candela');
const others = text('others');

/** A list of projects, each with its page and licence. @param {readonly import('../../lib/credits.js').Credit[]} list */
const credits = (list) => html`<ul class="st-credits" role="list">${list.map((c) => html`<li><a href=${c.url} target="_blank" rel="noopener noreferrer">${c.name}</a> <span>${c.licence}</span></li>`)}</ul>`;

/** A sheet's text once it is there. @param {Source<string>} source @param {(text: string) => unknown} show */
function sheet(source, show) {
  if (source.value !== undefined) return show(source.value);
  const why = source.failed.value;
  return why ? html`<cd-note tone="bad" text=${t('failed', { why })}></cd-note>` : html`<p class="settings-muted" role="status">${t('loading')}</p>`;
}

/** The parts opened: only their text is drawn (all of them are a megabyte). */
const open = signal(/** @type {ReadonlySet<number>} */ (new Set()));

/** @param {number} i  The part's place in the file: two may have the same title. @param {Event} e */
function toggled(i, e) {
  const now = new Set(open.value);
  if (/** @type {HTMLDetailsElement} */ (e.currentTarget).open) now.add(i); else now.delete(i);
  open.value = now;
}

/** @param {string} body */
const pre = (body) => html`<pre class="settings-log st-licence" tabindex="0">${body}</pre>`;

/** @type {import('../settings.js').Tab} */
export const tab = {
  uses: [],
  board: () => html`
    ${boardCard('Candela', html`
      ${row({ id: 'licence', heading: t('licence'), anywhere: true, content: opener('#/settings/about/licence', t('licence'), t('own')) })}
      ${row({ id: 'licence-texts', heading: t('texts'), anywhere: true, content: opener('#/settings/about/licence-texts', t('texts'), t('textsOf')) })}
      ${row({ id: 'discord', heading: t('help'), anywhere: true, content: outsideLink(DISCORD, 'Discord') })}
      <p class="st-legal">${t('independent')}</p>`)}
    ${boardCard(t('devices'), credits(CREDITS.devices))}
    ${boardCard(t('sound'), credits(CREDITS.sound))}
    ${boardCard(t('look'), credits(CREDITS.look))}
    ${boardCard(t('beside'), credits(CREDITS.beside))}
    ${boardCard(t('thanks'), html`<p class="st-legal st-thanks">${THANKS.join(' · ')}</p>`)}`,
  sheets: {
    licence: { heading: () => t('licence'), body: () => sheet(own, pre), uses: [own], wide: true },
    'licence-texts': {
      heading: () => t('texts'), uses: [others], wide: true,
      body: () => sheet(others, (all) => html`<div class="st-parts">${repeat(partsOf(all), (_, i) => i, (p, i) => html`<details ?open=${open.value.has(i)} @toggle=${(/** @type {Event} */ e) => toggled(i, e)}>
        <summary>${p.title}</summary>${open.value.has(i) ? pre(p.text) : nothing}</details>`)}</div>`),
    },
  },
};
