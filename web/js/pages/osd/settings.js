// The On-screen display page's "Display settings" (pages/osd.js): what is set
// once for the whole display, in a side sheet (kit/sheet.js) that leaves the
// preview in view and in use:
//
// - Text style: the colours and sizes every item takes unless it has its own.
// - When it shows: the key that shows and hides it, the windows it shows over,
//   the programs it always or never shows over, the program in front now, how
//   often the numbers change.
// - Frame rate: what it reads now, where from, and whether lighting and screens
//   get it too.
//
// Each part has an address (#/osd/settings/text-style, /when, /frame-rate), so a
// link opens the sheet there. Every change is saved at once (ctx.save).

import { html, nothing, render } from '../../base/lit.js';
import { isObj } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import { sentenceCase } from '../../lib/format.js';
import { fpsSourceText, frameRateText, hasProgram, usesFrameTimes } from '../../lib/osd.js';
import { knownGames, pickPrograms, programChips } from '../../editors/program-picker.js';
import { h } from '../../core.js';
import { onThisPc } from '../../shell.js';
import { adminButton } from '../performance.js';
import '../../kit/sheet.js';
import '../../kit/layout.js';
import '../../kit/form-row.js';
import '../../kit/switch.js';
import '../../kit/select.js';
import '../../kit/number.js';
import '../../kit/colour.js';
import '../../kit/hotkey.js';
import '../../kit/button.js';
import '../../kit/help.js';

/** The words it shows, in one place for translations. */
const t = messages('osd.settings', {
  heading: 'Display settings',
  style: 'Text style',
  styleHelp: 'Every item takes these, unless it has its own style.',
  labels: 'Labels',
  values: 'Values',
  units: 'Units',
  colourOf: '{name} colour',
  sizeOf: '{name} size',
  bold: 'Bold',
  on: 'On',
  off: 'Off',
  standard: 'Standard style',
  standardTitle: 'Candela’s own colours and sizes',
  when: 'When it shows',
  hotkey: 'Show and hide',
  hotkeyHelp: 'A key that shows and hides the display from any program, the game included. Without one, it shows whenever it is on. Other such keys are on the page Keybinds.',
  over: 'Over',
  overHelp: 'Every window: over whatever is in front, the desktop included. Fullscreen windows: only over a window that fills its monitor, a game in fullscreen or borderless fullscreen (a game in exclusive fullscreen covers every other window, Candela’s too; choose borderless in its settings). Named programs: only over the programs it always shows over and those a group or a layer shows only in. Single layers and groups have their own choice within this.',
  everyWindow: 'Every window',
  fullscreen: 'Fullscreen windows',
  named: 'Named programs',
  always: 'Always over',
  never: 'Never over',
  none: 'None',
  choose: 'Choose',
  change: 'Change',
  chooseAlways: 'Choose the programs it always shows over',
  chooseNever: 'Choose the programs it never shows over',
  alwaysTitle: 'Always show over',
  neverTitle: 'Never show over',
  alwaysIntro: 'The display shows over these programs whatever “Over” says (unless they are never shown over).',
  neverIntro: 'The display never shows over these programs, whatever else says so.',
  front: 'In front now',
  frontWindows: 'Known on Windows only.',
  frontNothing: 'Nothing Candela can name.',
  inFullscreen: 'Fullscreen',
  inWindow: 'In a window',
  alwaysShown: 'Always shown over',
  neverShown: 'Never shown over',
  alwaysOverIt: 'Always show over it',
  neverOverIt: 'Never show over it',
  updates: 'Updates',
  updatesHelp: 'How often the numbers change on screen. Slower is calmer to read and costs a little less.',
  rate250: '4 times a second',
  rate500: 'Twice a second',
  rate750: 'Every 0.75 s',
  rate1000: 'Once a second',
  frameRate: 'Frame rate',
  now: 'Now',
  source: 'Source',
  notMeasured: 'Not measured on this system',
  sourceElsewhere: 'RivaTuner Statistics Server or Windows’ graphics events, on Windows',
  needsAdmin: 'Candela counts frames with Windows’ graphics events, which Windows allows only with administrator rights. Without them it reads RivaTuner Statistics Server while it runs.',
  readsRtss: 'Candela counts frames itself with Windows’ graphics events. Without administrator rights it reads the frame rate from RivaTuner Statistics Server while it runs (only its numbers; nothing is changed).',
  lows: 'The 1% and 0.1% lows and the frame-time graph need each frame’s time, which RivaTuner Statistics Server doesn’t share: with administrator rights Candela counts the frames itself and shows them.',
  refusedHelp: 'Windows refused Candela’s count of frames although Candela has administrator rights. Candela tries again every minute; RivaTuner Statistics Server stands in while it runs.',
  aboutSource: 'About the source',
  getRtss: 'Get RivaTuner Statistics Server',
  forLighting: 'For lighting',
  forLightingText: 'Measure it for lighting and screens too',
  forLightingHelp: 'Publishes the signals game.fps and game.frame_time, and the lows game.fps_low_1 and game.fps_low_01 from Windows’ graphics events, for effects and screen dashboards, also while the display is hidden or off. Counts with Windows’ graphics events, which need administrator rights; without them it uses RivaTuner Statistics Server while it runs.',
});

const RTSS_URL = 'https://www.guru3d.com/download/rtss-rivatuner-statistics-server-download/';
/** The sheet's parts, by the last part of their address. */
export const SETTINGS_PARTS = ['text-style', 'when', 'frame-rate'];

/**
 * @param {{
 *   data: () => any, settings: () => any, layers: () => any[],
 *   save: (patch: object, onError?: (msg: string) => void) => any,
 *   signal: AbortSignal, opened: (open: boolean) => void, resized: () => void,
 * }} ctx
 */
export function createSettings(ctx) {
  const host = h('div', { class: 'osds-settings' });
  const sheet = /** @type {import('../../kit/sheet.js').CdSheet} */ (h('cd-sheet', { class: 'osds-sheet', heading: t('heading') }));
  sheet.body = host;
  sheet.addEventListener('open', () => { ctx.opened(true); requestAnimationFrame(ctx.resized); }, { signal: ctx.signal });
  sheet.addEventListener('close', () => ctx.opened(false), { signal: ctx.signal });
  sheet.addEventListener('size', () => requestAnimationFrame(ctx.resized), { signal: ctx.signal });

  /** What the service said of the last key chosen ('' none). */
  let keyError = '';
  /** The admin button's message (performance.js's adminButton fills it). */
  const adminMsg = h('div');
  /** Nodes kept between renders, by what they show: the chips and the source help. */
  const kept = new Map();
  const keep = (/** @type {string} */ name, /** @type {unknown} */ key, /** @type {() => Node} */ make) => {
    const k = JSON.stringify(key);
    const was = kept.get(name);
    if (was && was.k === k) return was.node;
    const node = make();
    kept.set(name, { k, node });
    return node;
  };

  const s = () => (isObj(ctx.settings()) ? ctx.settings() : {});
  const style = () => (isObj(s().style) ? s().style : {});
  const list = (/** @type {string} */ key) => (Array.isArray(s()[key]) ? s()[key] : []);
  const value = (/** @type {Event} */ e) => /** @type {any} */ (e.currentTarget).value;
  const saveStyle = (/** @type {object} */ patch) => ctx.save({ style: { ...style(), ...patch } });

  function styleRow(/** @type {string} */ name, /** @type {string} */ colour, /** @type {string | null} */ size) {
    const st = style();
    return html`<cd-form-row group label=${name} .content=${html`<div class="inline osds-style-row">
      <cd-colour compact hide-label label=${t('colourOf', { name })} .value=${st[colour] || '#ffffff'}
        @change=${(/** @type {Event} */ e) => saveStyle({ [colour]: value(e) })}></cd-colour>
      ${size ? html`<cd-number hide-label label=${t('sizeOf', { name })} unit="px" min="8" max="48" step="0.5" .value=${st[size] ?? null} nullable
        @change=${(/** @type {Event} */ e) => saveStyle({ [size]: value(e) })}></cd-number>` : nothing}
    </div>`}></cd-form-row>`;
  }

  function programs(/** @type {'allow' | 'block'} */ key) {
    const other = key === 'allow' ? 'block' : 'allow';
    const chosen = list(key);
    const chips = keep(key, [chosen, knownGames().length], () => programChips(chosen, (p) => ctx.save({ [key]: list(key).filter((q) => !hasProgram([q], p)) }), t('none')));
    const choose = async () => {
      const next = await pickPrograms({
        title: key === 'allow' ? t('alwaysTitle') : t('neverTitle'),
        intro: key === 'allow' ? t('alwaysIntro') : t('neverIntro'),
        chosen: list(key),
      });
      if (!next) return;
      // A program goes on one list only.
      ctx.save({ [key]: next, [other]: list(other).filter((p) => !hasProgram(next, p)) });
    };
    return html`<cd-form-row group label=${key === 'allow' ? t('always') : t('never')} .content=${html`<div class="osds-progs">
      ${chips}
      <cd-button small icon="games" label=${chosen.length ? t('change') : t('choose')} full-label=${key === 'allow' ? t('chooseAlways') : t('chooseNever')}
        @click=${choose}></cd-button></div>`}></cd-form-row>`;
  }

  function front() {
    const d = ctx.data();
    const f = d?.foreground;
    if (!isObj(f) || !f.process) {
      return html`<cd-form-row group label=${t('front')} .content=${html`<span class="help">${d?.supported === false ? t('frontWindows') : t('frontNothing')}</span>`}></cd-form-row>`;
    }
    const allowed = hasProgram(list('allow'), f.process);
    const blocked = hasProgram(list('block'), f.process);
    const put = (/** @type {'allow' | 'block'} */ key) => {
      const other = key === 'allow' ? 'block' : 'allow';
      ctx.save({ [key]: [...list(key), f.process], [other]: list(other).filter((p) => !hasProgram([p], f.process)) });
    };
    return html`<cd-form-row group label=${t('front')} .content=${html`<div class="osds-front">
      <span class="osds-front-line"><span class="osdp-exe">${f.process}</span>
        <span class="chip-sm">${f.fullscreen ? t('inFullscreen') : t('inWindow')}</span>
        ${allowed || blocked ? html`<span class="chip-sm">${allowed ? t('alwaysShown') : t('neverShown')}</span>` : nothing}</span>
      <span class="osds-front-acts">
        ${!allowed ? html`<cd-button small ghost label=${t('alwaysOverIt')} @click=${() => put('allow')}></cd-button>` : nothing}
        ${!blocked ? html`<cd-button small ghost label=${t('neverOverIt')} @click=${() => put('block')}></cd-button>` : nothing}
      </span></div>`}></cd-form-row>`;
  }

  /** Where the frame rate comes from, and what to do when it can't be read. */
  function sourceHelp() {
    const d = ctx.data();
    const fr = d?.frame_rate;
    const lowsWanted = usesFrameTimes(ctx.layers());
    return keep('source', [fr?.etw, fr?.rtss, d?.supported, lowsWanted], () => {
      const box = h('div', { class: 'osds-source-more' });
      const parts = [];
      if (fr?.etw === 'denied') {
        parts.push(h('cd-help', { label: t('aboutSource'), text: t('needsAdmin') }));
        const b = adminButton(adminMsg);
        if (b) parts.push(b);
      } else if (fr?.etw === 'refused') {
        parts.push(h('cd-help', { label: t('aboutSource'), text: t('refusedHelp') }));
      } else if (d?.supported !== false) {
        parts.push(h('cd-help', { label: t('aboutSource'), text: t('readsRtss') }));
      }
      // RTSS stands in only without Candela's own count: then the lows are missing.
      if (fr?.rtss && fr?.etw !== 'running' && lowsWanted) parts.push(h('cd-help', { label: t('aboutSource'), text: t('lows') }));
      if (!fr?.rtss && d?.supported !== false) parts.push(h('a', { href: RTSS_URL, target: '_blank', rel: 'noopener noreferrer', class: 'osds-rtss' }, t('getRtss')));
      box.append(...parts, adminMsg);
      return box;
    });
  }

  function template() {
    const d = ctx.data();
    const here = d?.supported !== false;
    const fr = d?.frame_rate;
    const line = here ? frameRateText(fr) : { text: t('notMeasured'), kind: '' };
    const src = here ? fpsSourceText(fr) : { text: t('sourceElsewhere'), kind: '' };
    const st = style();
    const keyErr = keyError || d?.status?.hotkey_error || '';
    return html`
      <section class="osds-set" data-set="text-style" aria-labelledby="osds-set-style">
        <div class="osds-set-head"><h3 id="osds-set-style">${t('style')}</h3><cd-help label=${t('style')} text=${t('styleHelp')}></cd-help></div>
        <cd-form>
          ${styleRow(t('labels'), 'label_color', 'label_size')}
          ${styleRow(t('values'), 'value_color', 'value_size')}
          ${styleRow(t('units'), 'unit_color', null)}
          <cd-switch layout="row" label=${t('bold')} text=${st.bold ? t('on') : t('off')} .checked=${!!st.bold}
            @change=${(/** @type {Event} */ e) => saveStyle({ bold: /** @type {any} */ (e.currentTarget).checked })}></cd-switch>
          <cd-form-row group label="" .content=${html`<cd-button small ghost label=${t('standard')} title=${t('standardTitle')}
            ?disabled=${!Object.keys(st).length} @click=${() => ctx.save({ style: null })}></cd-button>`}></cd-form-row>
        </cd-form>
      </section>
      <section class="osds-set" data-set="when" aria-labelledby="osds-set-when">
        <div class="osds-set-head"><h3 id="osds-set-when">${t('when')}</h3></div>
        <cd-form>
          <cd-hotkey layout="row" label=${t('hotkey')} help=${t('hotkeyHelp')} except="osd" modifiers .value=${s().hotkey || ''} .sign=${d?.status?.hotkey_sign ?? null}
            error=${keyErr || nothing} ?disabled=${!onThisPc()}
            @change=${(/** @type {Event} */ e) => { keyError = ''; ctx.save({ hotkey: value(e) || '' }, (msg) => { keyError = msg; update(); }); }}></cd-hotkey>
          <cd-select layout="row" label=${t('over')} help=${t('overHelp')} .value=${s().show_on || 'all'}
            .options=${[{ value: 'all', label: t('everyWindow') }, { value: 'fullscreen', label: t('fullscreen') }, { value: 'listed', label: t('named') }]}
            @change=${(/** @type {Event} */ e) => ctx.save({ show_on: value(e) })}></cd-select>
          ${programs('allow')}
          ${programs('block')}
          ${front()}
          <cd-select layout="row" label=${t('updates')} help=${t('updatesHelp')} .value=${String(s().refresh_ms || 250)}
            .options=${[['250', t('rate250')], ['500', t('rate500')], ['750', t('rate750')], ['1000', t('rate1000')]].map(([v, label]) => ({ value: v, label }))}
            @change=${(/** @type {Event} */ e) => ctx.save({ refresh_ms: Number(value(e)) })}></cd-select>
        </cd-form>
      </section>
      <section class="osds-set" data-set="frame-rate" aria-labelledby="osds-set-fps">
        <div class="osds-set-head"><h3 id="osds-set-fps">${t('frameRate')}</h3></div>
        <cd-form>
          <cd-form-row group label=${t('now')} .content=${html`<span class="state osds-fps-now ${line.kind}"><span class="dot"></span><span>${sentenceCase(line.text)}</span></span>`}></cd-form-row>
          <cd-form-row group label=${t('source')} .content=${html`<div class="osds-source"><span class="state ${src.kind}"><span class="dot"></span><span>${src.text}</span></span>${here ? sourceHelp() : nothing}</div>`}></cd-form-row>
          <cd-switch layout="row" label=${t('forLighting')} text=${s().fps_signals ? t('on') : t('off')} help=${t('forLightingHelp')} .checked=${!!s().fps_signals}
            @change=${(/** @type {Event} */ e) => ctx.save({ fps_signals: /** @type {any} */ (e.currentTarget).checked })}></cd-switch>
        </cd-form>
      </section>`;
  }

  function update() {
    // Only while it shows: the page draws it again when it opens.
    if (!sheet.open) return;
    render(template(), host);
  }

  /** Opens the sheet, at a part when given ('text-style', 'when', 'frame-rate'). */
  async function open(part = '') {
    render(template(), host);
    sheet.show();
    await sheet.updateComplete;
    if (!part) return;
    requestAnimationFrame(() => {
      const sec = host.querySelector(`[data-set="${part}"]`);
      if (!sec) return;
      sec.scrollIntoView({ block: 'start' });
      sec.classList.add('osds-set-shown');
      setTimeout(() => sec.classList.remove('osds-set-shown'), 1200);
    });
  }

  return {
    sheet,
    open,
    close: () => sheet.hide(),
    update,
    get isOpen() { return sheet.open; },
  };
}
