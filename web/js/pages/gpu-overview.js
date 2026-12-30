// @ts-check
// Performance page, the card's live side (the left column; on a narrow window
// a strip on top): what the card has on it now and what it does, worked out
// from `GET /api/gpu` and `GET /api/gpu-tune` (nothing of it is in the API as
// such):
//
// - `cardState`: the card's state at a glance, for the chooser of cards and
//   "On the card": needs attention (stock clocks put back by Candela, a
//   write-back the driver didn't take, a proposal after a crash, Apply at start
//   switched off for it), on trial ("Keep these values?" waits), tuned by
//   Candela, another program's values, or stock.
// - `appliedNow`: where the values that aren't stock came from: the running
//   profile's preset, a saved preset, a tuning result, values set on this page,
//   or another program.
// - `onCardPanel`: "On the card": the state, each value that isn't stock beside
//   its stock value, where they came from, GPU to stock; while changes wait,
//   what Apply would change.
// - `nowPanel`: power and core clock with their last minutes (the page keeps
//   them while it is open, lib/gpu-live.js CardHistory), then load, memory
//   clock and fans, small.
// - `heatPanel`: the temperatures, apart from the rest: the thermal map, then
//   the GPU's own (core, hot spot, memory) with their last minutes and the
//   board's sensors by place, each with its colour on the map's scale and its
//   highest since the page opened.
// - `plugPanel`: the current on each pin of the power plug, where Power
//   Detector+ or a WireView measures it.
// - `stripNumbers`: temperature, power and core clock for the narrow strip.
// - `chooserEntries`: each card for the chooser in the page's head.

import { html, nothing } from '../base/lit.js';
import { formatList, formatNumber, messages } from '../lib/i18n.js';
import { isObj } from '../lib/util.js';
import { fmtLive, nowOf, revertFailure, sameSetting, sameValue, savedText, secondsLeft, settingsOf, shortName, startGuard, stockBack } from '../lib/gpu.js';
import { boardOf, changeRows, effectiveMemMhz, fanTexts, HEATS, onCardRows, partTemps, plugOf, spanUnits, TRENDS, trendRange, trendScale, vramSensorsOf } from '../lib/gpu-live.js';
import { heatPart, heatStyle } from '../lib/heat.js';
import { boardList } from '../kit/gpu-board.js';
import { GOING } from '../lib/gpu-tune.js';
import { gpuSaid } from '../lib/gpu-words.js';
import { presetName, presetOnCard } from './gpu-presets.js';
import { tuneCardOf } from './gpu-tune.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/help.js';
import '../kit/pins.js';
import '../kit/sparkline.js';

/** The words it shows, in one place for translations. */
const t = messages('performance.live', {
  attention: 'Needs attention',
  trial: 'On trial',
  tuning: 'Being tuned',
  tuned: 'Tuned by Candela',
  other: 'Another program’s values',
  stock: 'Stock',
  whyRevert: 'The values from before couldn’t be put back.',
  whyCrash: 'It crashed with tuned values on.',
  whyStartOff: 'Apply at start was switched off.',
  byProfile: 'Profile “{profile}” applies preset “{preset}”.',
  byResult: 'The “{goal}” tuning result.',
  byPreset: 'Preset “{preset}”.',
  byPage: 'Values you applied on this page.',
  byTuning: 'Automatic tuning tries these values; stock goes back when it ends.',
  byOther: 'Set by another program, or before Candela started.',
  byStock: 'The card runs its own stock values.',
  onTrial: 'On trial: these values go back by themselves unless you keep them.',
  onCard: 'On the card',
  onCardNow: 'On the card now',
  aboutOnCard: 'About what is on the card',
  nothingUntil: 'Nothing changes on the card until you apply a change.',
  startOn: 'Candela applies {saved} each time it starts.',
  startNothing: 'Apply at start is on; nothing is saved for this card.',
  startOff: 'Values last until the PC restarts or the driver reloads (Apply at start is off).',
  whenStarts: 'When Candela starts',
  stockValue: 'stock {value}',
  wouldChange: 'Apply would change',
  setByHand: 'Set by hand',
  raise: 'raise',
  raiseTitle: 'A raise: Candela asks before it applies it',
  readings: 'Power, clocks, load and fans',
  now: 'Now',
  lastMin: { one: 'last minute', other: 'last {n} min' },
  lastS: 'last {n} s',
  rangeTitle: 'Lowest and highest in this time',
  temperature: 'Temperature',
  power: 'Power',
  ofLimit: 'of {limit}',
  coreClock: 'Core clock',
  boost: 'boost {clock}',
  load: 'Load',
  memoryClock: 'Memory clock',
  effective: 'effective',
  // The temperatures, apart from the other readings.
  temperatures: 'Temperatures',
  gpu: 'GPU',
  hotspot: 'Hot spot',
  vram: 'VRAM',
  board: 'Board',
  'part.core': 'Core VRM',
  'part.soc': 'SoC VRM',
  'part.memory': 'Memory VRM',
  'part.cache': 'Cache dies',
  'part.top': 'Top',
  'part.left': 'Left',
  'part.right': 'Right',
  'part.bottom': 'Bottom',
  highest: 'highest {c}',
  highestHead: 'Highest',
  highestTitle: 'Highest since this page opened',
  vramSensors: { one: '{n} sensor', other: '{n} sensors, {lo}–{hi} °C' },
  guess: 'Candela’s guess: which of this pair’s two sensors sits here isn’t known.',
  // Why the hot spot or the memory has no temperature. {names}: "Hot spot and VRAM".
  'note.pawnio_missing': 'needs PawnIO',
  'note.pawnio_old': 'needs a newer PawnIO',
  'note.no_rights': 'needs administrator rights',
  'note.paused': 'paused while a game runs',
  'note.failed': 'couldn’t be read',
  settings: 'Settings',
  plug: 'Power plug',
  plugTitle: 'Current per pin, from {from}',
  demo: 'Demo',
  notApplied: { one: '{n} change not applied', other: '{n} changes not applied' },
});

/** @typedef {'attention' | 'trial' | 'tuned' | 'other' | 'stock'} StateKey */
/** @typedef {{ key: StateKey, text: string, tone: '' | 'ok' | 'warn' | 'bad', why: string }} CardState */

/** Why a card needs attention when Apply at start was switched off for it. */
export const START_OFF = 'start-off';

/** @param {unknown} v @returns {v is number} */
const num = (v) => typeof v === 'number' && Number.isFinite(v);

/** A reading with its digits: "34.8", "1,905". @param {number} v @param {number} d */
const fixed = (v, d) => formatNumber(v, { minimumFractionDigits: d, maximumFractionDigits: d });

/** The power limit in watts, when the card has one in watts. @param {any} g */
export const limitW = (g) => (g?.power_limit?.supported !== false && g?.power_limit?.unit === 'W' && num(g?.power_limit?.current) ? g.power_limit.current : null);

/**
 * The latest tuning result whose values card `g` has now (each value it sets
 * matches the card's), or null.
 * @param {any} g @param {any} tuneCard  The card in `GET /api/gpu-tune`.
 * @returns {any}
 */
export function resultOnCard(g, tuneCard) {
  const latest = Array.isArray(tuneCard?.latest) ? tuneCard.latest : [];
  const keys = settingsOf(g);
  for (const rec of latest) {
    if (!isObj(rec?.apply) || !(rec.state === 'found' || rec.state === 'unconfirmed')) continue;
    const entries = Object.entries(rec.apply);
    if (!entries.length) continue;
    let all = true;
    let moved = false;
    for (const [field, v] of entries) {
      const key = keys.find((k) => g?.[k]?.field === field);
      const c = key ? g[key] : null;
      if (!c?.supported || !sameSetting(/** @type {any} */ (v), nowOf(c), c.step)) { all = false; break; }
      if (c.changed) moved = true;
    }
    if (all && moved) return rec;
  }
  return null;
}

/**
 * Where the values on card `g` that aren't stock came from.
 * @param {any} g @param {any} data  `GET /api/gpu`. @param {any} tune  `GET /api/gpu-tune` (or null).
 * @returns {{ source: string, by: 'profile' | 'preset' | 'result' | 'candela' | 'tuning' | 'other' | 'stock', goal: string }}
 */
export function appliedNow(g, data, tune) {
  const changed = settingsOf(g).filter((k) => g?.[k]?.supported && g[k].changed);
  if (!changed.length) return { source: t('byStock'), by: 'stock', goal: '' };
  const live = tune?.live;
  if (live?.tune && live.card_id === g.id && GOING.has(live.state)) return { source: t('byTuning'), by: 'tuning', goal: '' };
  const st = data?.profile_presets?.[g.id];
  if (isObj(st) && st.state === 'applied' && typeof st.profile === 'string') {
    return { source: t('byProfile', { profile: st.profile, preset: presetName(st.name || st.preset) }), by: 'profile', goal: '' };
  }
  const rec = resultOnCard(g, tuneCardOf(tune, g.id));
  if (rec) return { source: t('byResult', { goal: gpuSaid(rec.goal_name || rec.goal) }), by: 'result', goal: String(rec.goal || '') };
  const preset = presetOnCard(g, data);
  if (preset && preset !== 'Default') return { source: t('byPreset', { preset }), by: 'preset', goal: '' };
  const mine = changed.every((k) => g[k].unreported || (typeof g[k].saved === 'number' && sameValue(g[k].saved, g[k].current, g[k].step)) || (g[k].saved_no_limit && g[k].no_limit));
  return mine ? { source: t('byPage'), by: 'candela', goal: '' } : { source: t('byOther'), by: 'other', goal: '' };
}

/**
 * Card `g`'s state at a glance. `why` names the reason a card needs attention
 * (START_OFF when Apply at start was switched off for it).
 * @param {any} g @param {any} data @param {any} tune
 * @returns {CardState}
 */
export function cardState(g, data, tune) {
  const id = g.id;
  const back = stockBack(data, id);
  const failed = revertFailure(data, id);
  const proposal = tuneCardOf(tune, id)?.proposal;
  const guard = startGuard(data);
  const off = guard.off && !data?.apply_at_start && (!guard.off.cards.length || guard.off.cards.includes(id) || guard.off.cards.includes(g.name));
  if (failed) return { key: 'attention', text: t('attention'), tone: 'bad', why: t('whyRevert') };
  if (back) return { key: 'attention', text: t('attention'), tone: back.restored ? 'warn' : 'bad', why: back.heading };
  if (proposal) return { key: 'attention', text: t('attention'), tone: 'warn', why: t('whyCrash') };
  const left = secondsLeft(data?.trials?.[id]);
  if (left !== null) return { key: 'trial', text: t('trial'), tone: 'warn', why: '' };
  if (off) return { key: 'attention', text: t('attention'), tone: 'warn', why: START_OFF };
  const a = appliedNow(g, data, tune);
  if (a.by === 'stock') return { key: 'stock', text: t('stock'), tone: '', why: '' };
  if (a.by === 'tuning') return { key: 'trial', text: t('tuning'), tone: 'warn', why: '' };
  if (a.by === 'other') return { key: 'other', text: t('other'), tone: '', why: '' };
  return { key: 'tuned', text: t('tuned'), tone: 'ok', why: '' };
}

/** The words of a state's reason, for its tooltip. @param {CardState} s */
const whyText = (s) => (s.why === START_OFF ? t('whyStartOff') : s.why);

/**
 * "On the card": the state, where the values came from, each value that isn't
 * stock beside its stock value, GPU to stock (`stock`, the page's button), and
 * while changes wait what Apply would change, old → new, a raise marked. What
 * happens at start, and that nothing changes until it is applied, behind "?".
 * @param {any} g @param {any} data @param {any} tune
 * @param {{ changes: import('../lib/gpu.js').Change[], stock: unknown, startHref: string, manualHref: string }} at
 *   `manualHref`: Set by hand's address, '' while it shows.
 */
export function onCardPanel(g, data, tune, at) {
  const a = appliedNow(g, data, tune);
  const s = cardState(g, data, tune);
  const rows = onCardRows(g);
  const pending = changeRows(g, at.changes);
  const left = secondsLeft(data?.trials?.[g.id]);
  const saved = savedText(g);
  const start = data?.apply_at_start ? saved ? t('startOn', { saved }) : t('startNothing') : t('startOff');
  const help = html`<p>${t('nothingUntil')}</p><p data-role="applied-start">${start} <a href=${at.startHref}>${t('whenStarts')}</a></p>`;
  return html`<section class="gpu-oncard" data-sec="applied" data-state=${s.key} aria-label=${t('onCardNow')}>
    <div class="gpu-oncard-head">
      <h3>${t('onCard')}</h3>
      <cd-badge tone=${s.tone || nothing} data-role="card-state" title=${whyText(s) || nothing}>${s.text}</cd-badge>
      <cd-help label=${t('aboutOnCard')} .content=${help}></cd-help>
      ${at.stock}
    </div>
    ${left !== null || a.by !== 'stock' ? html`<p class="gpu-oncard-source" data-role="applied-source">${left !== null ? t('onTrial') : a.source}</p>` : nothing}
    ${rows.length ? html`<ul class="gpu-oncard-values" data-role="applied-values">${rows.map((r) => html`<li data-key=${r.key}><span>${r.label}</span>
      <strong>${r.now}</strong><small>${r.stock ? t('stockValue', { value: r.stock }) : ''}</small></li>`)}</ul>` : nothing}
    ${pending.length ? html`<div class="gpu-oncard-pending" data-role="side-pending">
      <p><strong>${t('wouldChange')}</strong>${at.manualHref ? html` · <a href=${at.manualHref}>${t('setByHand')}</a>` : nothing}</p>
      <ul>${pending.map((r) => html`<li data-key=${r.key}><span>${r.label}</span><strong>${r.from} → ${r.to}</strong>${r.raise
        ? html`<small data-role="raise" title=${t('raiseTitle')}>${t('raise')}</small>` : html`<small></small>`}</li>`)}</ul>
    </div>` : nothing}
  </section>`;
}

/** Each main reading's label. @param {string} key */
const trendLabel = (key) => (key === 'temp' ? t('temperature') : key === 'power' ? t('power') : t('coreClock'));

/** A reading's line over the last minutes, on its calm scale. @param {import('../lib/gpu-live.js').TrendOf} tr @param {import('../lib/gpu-live.js').CardHistory | undefined} hist @param {number} now @param {number | null} lim */
function trendLine(tr, hist, now, lim) {
  const span = hist ? hist.span(now) : 10_000;
  const s = hist?.series[tr.key];
  const st = s ? s.stats(now - span, now) : null;
  const [lo, hi] = trendScale(tr.key, st, lim);
  return { st, line: html`<cd-sparkline kind=${tr.kind} .data=${s ?? null} .span=${span} .min=${lo} .max=${hi}></cd-sparkline>` };
}

/**
 * One main reading: its label with what goes beside it, then its value and
 * its last minutes as a line. Fixed places, so nothing moves as the numbers change.
 * @param {{ k: string, label: unknown, end: unknown, value: unknown, line: unknown, heat?: string, title?: string }} r
 */
const trow = (r) => html`<div class="gpu-trow" data-k=${r.k} title=${r.title || nothing}>
  <span class="gpu-trow-label">${r.heat !== undefined ? html`<i class="gpu-heat-dot" .style=${r.heat}></i>` : nothing}${r.label}</span>
  <span class="gpu-trow-range">${r.end}</span>
  <span class="gpu-trow-value">${r.value}</span>
  ${r.line}
</div>`;

/** "last 2 min": how much of the past the lines show. @param {import('../lib/gpu-live.js').CardHistory | undefined} hist @param {number} now */
function spanWords(hist, now) {
  const u = spanUnits(hist ? hist.span(now) : 10_000);
  return u.unit === 'min' ? t('lastMin', { n: u.n }) : t('lastS', { n: u.n });
}

/**
 * Power (against its limit) and core clock now, each with its last minutes as a
 * line and their lowest and highest then; under them load, memory clock and
 * every fan the card reports.
 * @param {any} g @param {import('../lib/gpu-live.js').CardHistory | undefined} hist @param {number} now
 */
export function nowPanel(g, hist, now) {
  const lim = limitW(g);
  /** @type {[string, string, string, string][]} */
  const cells = [];
  if (num(g.live?.load_pct)) cells.push(['load', t('load'), fmtLive(g.live.load_pct, '%'), '']);
  const eff = effectiveMemMhz(g);
  if (eff !== null || num(g.live?.mem_clock_mhz)) cells.push(['mem', t('memoryClock'), fmtLive(eff ?? g.live.mem_clock_mhz, 'MHz'), eff !== null ? t('effective') : '']);
  fanTexts(g.live).filter((f) => f.text !== '–').forEach((f, i) => cells.push([`fan${i}`, f.label, f.text, '']));
  return html`<section class="gpu-trends" data-sec="readings" aria-label=${t('readings')}>
    <div class="gpu-trends-head"><h3>${t('now')}</h3><span data-role="span">${spanWords(hist, now)}</span></div>
    ${TRENDS.filter((tr) => tr.key !== 'temp').map((tr) => {
      const v = g.live?.[tr.field];
      const { st, line } = trendLine(tr, hist, now, lim);
      const beside = tr.key === 'power' && lim !== null ? t('ofLimit', { limit: fmtLive(lim, 'W') })
        : tr.key === 'clock' && num(g.live?.boost_clock_mhz) ? t('boost', { clock: fmtLive(g.live.boost_clock_mhz, 'MHz') }) : '';
      return trow({
        k: tr.key, label: html`${trendLabel(tr.key)}${beside ? html` <small>${beside}</small>` : nothing}`, end: html`<span title=${t('rangeTitle')}>${trendRange(st)}</span>`,
        value: html`<b>${num(v) ? fixed(v, tr.digits) : '–'}</b> <small>${tr.unit}</small>`, line,
      });
    })}
    ${cells.length ? html`<dl class="gpu-others">${cells.map(([k, label, text, sub]) => html`<div data-k=${k}><dt>${label}</dt><dd>${text}${sub ? html` <small>${sub}</small>` : nothing}</dd></div>`)}</dl>` : nothing}
  </section>`;
}

/** Each of the GPU's own temperatures' label. @param {string} key */
const heatLabel = (key) => (key === 'temp' ? t('gpu') : key === 'hotspot' ? t('hotspot') : t('vram'));

/** @type {Record<ReturnType<typeof partTemps>[number]['key'], () => string>} */
const PARTS = {
  core: () => t('part.core'), soc: () => t('part.soc'), memory: () => t('part.memory'), cache: () => t('part.cache'),
  top: () => t('part.top'), left: () => t('part.left'), right: () => t('part.right'), bottom: () => t('part.bottom'),
};

/** Reasons that Settings › This PC can put right. */
const FIXABLE = ['pawnio_missing', 'pawnio_old'];
/** @type {Record<string, () => string>} */
const NOTES = {
  pawnio_missing: () => t('note.pawnio_missing'), pawnio_old: () => t('note.pawnio_old'), no_rights: () => t('note.no_rights'),
  paused: () => t('note.paused'), failed: () => t('note.failed'),
};

/**
 * Why the hot spot or the memory has no temperature though the card has one:
 * a few words, the whole reason in the tooltip, the way to Settings where it helps.
 * @param {any} g
 */
function missingHeat(g) {
  const note = g.live?.temps_note;
  if (!isObj(note) || typeof note.code !== 'string') return nothing;
  const names = [num(g.live?.hotspot_c) ? '' : t('hotspot'), num(g.live?.vram_temp_c) ? '' : t('vram')].filter(Boolean);
  if (!names.length) return nothing;
  const why = Object.hasOwn(NOTES, note.code) ? NOTES[note.code]() : t('note.failed');
  return html`<p class="gpu-heat-note" data-role="temps-note" data-code=${note.code} title=${gpuSaid(note.message) || nothing}>
    <span>${formatList(names)}</span><span>${why}${FIXABLE.includes(note.code) ? html` · <a href="#/settings/pc/dependencies">${t('settings')}</a>` : nothing}</span></p>`;
}

/**
 * The temperatures, apart from everything else: the thermal map (`map`, the
 * page's), the GPU's own with their last minutes, and the board's sensors by
 * place as bars, each with its colour on the map's scale and its highest since
 * the page opened.
 * @param {any} g @param {import('../lib/gpu-live.js').CardHistory | undefined} hist @param {number} now @param {unknown} map
 */
export function heatPanel(g, hist, now, map) {
  const board = boardOf(g.power_detector?.state === 'ok' ? g.power_detector.board : null);
  const rows = [
    ...(board ? boardList(board.sensors, board.layout, board.placed) : []).map((x) => ({ key: `w${x.word}`, name: x.name, c: x.c, spot: x.spot, guess: x.guess })),
    ...partTemps(g).map((x) => ({ key: `part.${x.key}`, name: PARTS[x.key](), c: x.c, spot: null, guess: false })),
  ];
  const sensors = vramSensorsOf(g.live);
  const high = hist?.highest ?? {};
  return html`<section class="gpu-heats" data-sec="temperatures" aria-label=${t('temperatures')}>
    <div class="gpu-trends-head"><h3>${t('temperatures')}</h3></div>
    ${map}
    ${HEATS.map((tr) => {
      const v = g.live?.[tr.field];
      if (!num(v)) return nothing;
      const single = tr.key === 'vram' && sensors ? t('vramSensors', { n: sensors.each.length, lo: Math.round(sensors.lo), hi: Math.round(sensors.hi) }) : '';
      return trow({
        k: tr.key, heat: heatStyle(v), label: html`${heatLabel(tr.key)}${single ? html` <small>${single}</small>` : nothing}`,
        title: single && sensors ? sensors.each.map((x) => `${x.id}: ${Math.round(x.c)} °C`).join(' · ') : '',
        end: num(high[tr.key]) ? html`<span title=${t('highestTitle')}>${t('highest', { c: `${Math.round(high[tr.key])}°` })}</span>` : nothing,
        value: html`<b>${fixed(v, 0)}</b> <small>°C</small>`, line: trendLine(tr, hist, now, null).line,
      });
    })}
    ${missingHeat(g)}
    ${rows.length ? html`<div class="gpu-boardlist" data-role="board-temps">
      <p class="gpu-boardlist-head"><span>${t('board')}</span><span title=${t('highestTitle')}>${t('highestHead')}</span></p>
      <ul>${rows.map((x) => {
        const top = high[x.key];
        return html`<li data-key=${x.key} data-spot=${x.spot?.name ?? nothing} title=${[x.spot ? `${x.spot.name}, ${x.spot.place}.` : '', x.guess ? t('guess') : ''].filter(Boolean).join(' ') || nothing}>
          <span class="gpu-boardlist-name">${x.name}</span>
          <span class="gpu-heat-bar" aria-hidden="true" .style=${`${heatStyle(x.c)}; --v: ${heatPart(x.c)}; --top: ${heatPart(top)}`}><i></i>${num(top) ? html`<s></s>` : nothing}</span>
          <b>${Math.round(x.c)} °C</b><span class="gpu-boardlist-top"><span class="vh">${t('highestHead')} </span>${num(top) ? `${Math.round(top)}°` : '–'}</span>
        </li>`;
      })}</ul></div>` : nothing}
  </section>`;
}

/**
 * The current on each pin of the card's power plug, nothing where neither the
 * card nor a WireView measures it.
 * @param {any} g @param {import('../state.js').Reading[]} readings  `GET /api/sensors`, for a WireView.
 */
export function plugPanel(g, readings) {
  const p = plugOf(g, readings);
  if (!p) return nothing;
  return html`<section class="gpu-plug" data-sec="plug" title=${t('plugTitle', { from: p.from })}>
    <cd-pins kind="" label=${t('plug')} .pins=${p.amps} .volts=${p.volts} .warn=${p.warnA} .limit=${p.alertA} .max=${Math.max(11, Math.ceil(Math.max(...p.amps)))}></cd-pins>
  </section>`;
}

/**
 * The three main readings for the narrow strip: each number with a small line
 * of its last minutes.
 * @param {any} g @param {import('../lib/gpu-live.js').CardHistory | undefined} hist @param {number} now
 */
export function stripNumbers(g, hist, now) {
  const lim = limitW(g);
  return html`<dl class="gpu-strip-now" data-role="strip-now">${TRENDS.map((tr) => {
    const v = g.live?.[tr.field];
    return html`<div data-k=${tr.key}><dt>${trendLabel(tr.key)}</dt><dd>${num(v) ? fixed(v, tr.digits) : '–'} <small>${tr.unit}</small></dd>
      ${trendLine(tr, hist, now, lim).line}</div>`;
  })}</dl>`;
}

/**
 * Each card for the chooser in the page's head: its model (numbered when two
 * have the same, `names`), "Demo" or its vendor, its state, changes not applied,
 * and its temperature and power in whole numbers.
 * @param {any[]} gpus @param {any} data @param {any} tune
 * @param {{ name: (id: string) => string, pending: (id: string) => number, vendor: (g: any) => string }} at
 * @returns {{ id: string, short: string, name: string, state: CardState, text: string, live: string, pending: number }[]}
 */
export function chooserEntries(gpus, data, tune, at) {
  return gpus.map((x) => {
    const name = at.name(x.id);
    const demo = x.backend === 'demo';
    const short = shortName(name, demo);
    const vendor = at.vendor(x);
    const state = cardState(x, data, tune);
    const n = at.pending(x.id);
    const preset = presetOnCard(x, data);
    const text = [
      demo ? t('demo') : vendor && !short.toLowerCase().includes(vendor.toLowerCase()) ? vendor : '',
      state.key === 'tuned' && preset && preset !== 'Default' ? preset : state.text,
      n ? t('notApplied', { n }) : '',
    ].filter(Boolean).join(' · ');
    const live = [[x.live?.temp_c, '°C'], [x.live?.power_w, 'W']].filter(([v]) => num(v))
      .map(([v, u]) => `${formatNumber(Math.round(/** @type {number} */ (v)))} ${u}`).join(' · ');
    return { id: x.id, short, name, state, text, live, pending: n };
  });
}
