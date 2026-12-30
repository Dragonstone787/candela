// @ts-check
// Settings › This PC's Screen capture card: screen capture, which lighting that
// follows the picture at a monitor's edges needs, and the screens Candela sees.

import { html, nothing } from '../../base/lit.js';
import { api } from '../../lib/api.js';
import { humanize } from '../../lib/format.js';
import { isObj, num } from '../../lib/util.js';
import '../../kit/number.js';
import { row, switchRow, val } from './board.js';
import { Source } from './source.js';
import { here, setSetting, settings, value } from './store.js';
import { messages } from '../../lib/i18n.js';
import { screenName } from '../../lib/reading-names.js';

const t = messages('settings.ambience', {
  enabled: 'Screen capture',
  enabledFor: 'For the screen ambience effect; runs only while a layer uses it.',
  fps: 'Capture rate limit',
  fpsSaid: 'Capture rate limit: {v} fps',
  screens: 'Screens',
  looking: 'Looking for screens…',
  cant: 'This service version can’t list screens.',
  none: 'No screens found.',
  backend: 'Captured through {b}.',
  screenN: 'Screen {n}',
  primary: ', primary',
  hdr: ', HDR',
  idle: 'Idle: no layer uses the screen',
  ok: 'Capturing',
  black: 'The picture is black',
  lost: 'Capture lost, trying again',
  unsupported: 'No screen capture on this system',
});
/** What the capture's state says. */
const STATES = /** @type {Record<string, [string, '' | 'ok' | 'warn' | 'bad']>} */ ({
  idle: [t('idle'), ''],
  ok: [t('ok'), 'ok'],
  black: [t('black'), 'warn'],
  lost: [t('lost'), 'bad'],
  unsupported: [t('unsupported'), 'bad'],
});

/** The screens Candela sees, with the capture's state; null from a service that can't list them. */
export const screens = new Source(() => api.get('/api/screens').then((v) => (isObj(v) ? v : null), () => null));

/** The Screen capture card's rows; nothing from a service without screen settings. */
export function captureRows() {
  const sc = settings.value?.screen;
  if (!isObj(sc)) return nothing;
  const s = screens.value;
  const cap = isObj(s?.capture) ? s.capture : null;
  const [text, tone] = STATES[cap?.state] ?? [cap ? humanize(String(cap.state || 'unknown')) : '', /** @type {const} */ ('')];
  const list = Array.isArray(s?.screens) ? s.screens : [];
  const names = s === undefined ? t('looking') : s === null ? t('cant') : list.length
    ? list.map((/** @type {any} */ x) => `${x.name ? screenName(x.name) : t('screenN', { n: num(x.index) + 1 })} ${x.width}×${x.height}${x.primary ? t('primary') : ''}${x.hdr ? t('hdr') : ''}`).join(' · ')
    : t('none');
  return html`
    ${'enabled' in sc ? switchRow({
      id: 'capture', path: ['screen', 'enabled'], heading: t('enabled'), help: [t('enabledFor'), cap?.backend ? t('backend', { b: cap.backend }) : ''].filter(Boolean).join(' '),
      aside: cap?.error ? `${text}: ${cap.error}` : text, tone: tone === 'ok' ? '' : tone,
    }) : nothing}
    ${'max_fps' in sc ? row({
      id: 'capture-fps', heading: t('fps'),
      content: html`<cd-number label=${t('fps')} hide-label unit="fps" min="1" max="60" step="1" .value=${num(value(['screen', 'max_fps']), 30)} ?disabled=${!here()}
        @change=${(/** @type {Event} */ e) => setSetting('capture-fps', ['screen', 'max_fps'], /** @type {any} */ (e.currentTarget).value, { said: (/** @type {number} */ v) => t('fpsSaid', { v }) })}></cd-number>`,
    }) : nothing}
    ${row({ id: 'screens', heading: t('screens'), anywhere: true, content: val(names, { dim: !list.length }) })}`;
}
