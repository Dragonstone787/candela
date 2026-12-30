// Performance page, the parts of a card that read: the live values the card
// offers beyond those of its live side (gpu-overview.js), counted as the card
// maker's tools count them, with the memory's single sensors and Power
// Detector+'s board temperatures by name; the PCI Express link's health
// from NVML's error counters; ASUS Power Detector+ on ROG Astral cards; and the
// card maker's modes as buttons. A mode is applied by the page's own change
// path (gpu.js): the same checks and "Keep these values?" trial.
//
// The readings are Lit templates; the link's health, Power Detector+ and the
// modes are built with h() and kept by the page, one of each per card (the
// link's health counts from when the page opened).

import { isObj } from '../lib/util.js';
import { fmtLive } from '../lib/gpu.js';
import { formatNumber, messages } from '../lib/i18n.js';
import {
  fmtAmps, fmtVolts, modeIsOn, modeText, pcieHealth, pcieText, pinView,
  videoText, vramSensorsOf, vramText,
} from '../lib/gpu-live.js';
import { gpuSaid } from '../lib/gpu-words.js';
import { html, nothing } from '../base/lit.js';
import { fill, h } from '../core.js';
import { note } from '../ui.js';
import '../kit/help.js';

const t = messages('performance.readings', {
  'reading.voltage': 'Voltage',
  'reading.vramUse': 'Video memory',
  'reading.memLoad': 'Memory controller',
  'reading.video': 'Video engines',
  'reading.pcieLink': 'PCIe link',
  'reading.base': 'Base clock',
  'reading.sm': 'SM clock',
  'reading.videoClock': 'Video clock',
  'reading.modulePower': 'Module power',
  'reading.memPower': 'Memory power',
  memBusy: 'How busy the memory bus is',
  atMost: 'max {max}',
  smClock: 'The shader cores’ clock',
  videoClock: 'The video encoder’s and decoder’s clock',
  modulePower: 'The GPU and its memory together',
  vramSensors: 'Memory sensors: which chip each sits in isn’t known',
  vramSensor: 'Memory sensor {n}',
  'board.confirmed': 'Board temperatures (Power Detector+)',
  'board.placed': 'Board temperatures (Power Detector+; placed by you)',
  'board.some': 'Board temperatures (Power Detector+; {n} of 8 placed by you, the others by GPU Tweak III’s side)',
  'board.unconfirmed': 'Board temperatures (Power Detector+; named by GPU Tweak III’s side, places not confirmed)',
  word: 'Word {n}',
  offMap: 'not on GPU Tweak III’s map',
  placedAt: '{name}, {place}, placed by you',
  'fps.why': 'A frame rate cap is a setting of the driver’s game profiles, not of the card.',
  'fps.amd': 'Set it in AMD Software, in a game’s settings (Radeon Chill).',
  'fps.nvidia': 'Set it in the NVIDIA App or NVIDIA Control Panel under Max Frame Rate.',
  'fps.other': 'Set it in the graphics driver’s own app.',
  'pcie.title': 'PCIe link health',
  'pcie.none': 'This card’s driver doesn’t count PCIe errors.',
  'pcie.retrained': { one: 'The link retrained {count} time, normal when it changes speed to save power.', other: 'The link retrained {count} times, normal when it changes speed to save power.' },
  'pcie.rising': 'Errors are rising: {errors} since this page opened.',
  'pcie.reseat': 'Reseat the card or its riser cable, or set the slot’s PCIe speed in the BIOS one step lower.',
  'pcie.steady': { one: '{count} error counted since the driver loaded, none since this page opened.', other: '{count} errors counted since the driver loaded, none since this page opened.' },
  'pcie.ok': 'No errors since the driver loaded.',
  'pd.warning': { one: 'Pin {pins}: above 9.2 A, where ASUS warns.', other: 'Pins {pins}: above 9.2 A, where ASUS warns.' },
  'pd.alert': { one: 'Pin {pins}: above 12.5 A, where ASUS raises an alert.', other: 'Pins {pins}: above 12.5 A, where ASUS raises an alert.' },
  'pd.critical': { one: 'Pin {pins}: above 17 A, where GPU Tweak III shuts the PC down.', other: 'Pins {pins}: above 17 A, where GPU Tweak III shuts the PC down.' },
  'level.warning': 'warning',
  'level.alert': 'alert',
  'level.critical': 'critical',
  'pd.peak': 'The most since Candela started reading',
  'pd.pin': 'Pin {pin}',
  'pd.currents': 'Pin currents: {list}.',
  'pd.pinAmps': 'pin {pin} {amps}',
  'pd.pinAmpsLevel': 'pin {pin} {amps} ({level})',
  'pd.dead': { one: 'Pin {pins} carries no current: check that the plug sits fully home.', other: 'Pins {pins} carry no current: check that the plug sits fully home.' },
  'pd.highest': 'Highest {amps} on pin {pin}',
  'pd.highestAbove': 'Highest {amps} on pin {pin}, {pct} % above the average pin',
  'pd.sessionMax': 'most since Candela started reading: {amps}',
  'pd.input': 'input {volts}',
  'pd.legend': 'Lines: {warn} per pin, where ASUS warns (GPU Tweak III turns the pin red), and {alert}, its alert. Each pin is rated for {rating}. The tick on a bar: its most since Candela started reading.',
  'pd.about': 'The current and voltage on each of the six 12 V pins of the card’s 12V-2x6 connector, and eight board temperatures, from ASUS’s Power Detector+ chip on the card.',
  'pd.experimental': 'Candela reads it with experimental drivers on.',
  'pd.turnOn': 'Turn on experimental drivers in Modules',
  'pd.failed': 'Couldn’t read Power Detector+.',
  'pd.noReason': 'No reason given.',
  'pd.waiting': 'Waiting for the first reading.',
  'pd.unreported': '{card} is read like the ROG Astral cards owners have reported; nobody has reported this model yet.',
  'pd.unreportedThis': 'This card is read like the ROG Astral cards owners have reported; nobody has reported this model yet.',
  'modes.title': 'The card maker’s modes',
  'modes.help': 'About the card maker’s modes',
  'modes.about': 'Only modes whose values the card maker publishes for this card. A mode is a change like any other: keep it, or it goes back by itself.',
  'modes.source': 'Source: {sources}',
  noVoltage: 'NVIDIA documents no way to change a GeForce card’s voltage (GPU Tweak III’s GPU voltage, MSI Afterburner’s core voltage). The tools that offer it use an undocumented driver call, and Candela writes nothing undocumented to a graphics card.',
});

/**
 * A section's heading on a card: the kit's section heading (as on every page),
 * level 3 under the card's name.
 * @param {string} text
 */
export const secHead = (text) => h('div', { class: 'kit-section-title gpu-group-head' }, h('h3', {}, text));

/** @param {unknown} v @returns {v is number} */
const num = (v) => typeof v === 'number' && Number.isFinite(v);

/** @typedef {{ text: string, sub?: string | null, title?: string }} Shown */
/** @typedef {[string, () => string, (g: any) => Shown | null]} Reading  Its key, label (in the language on show), and what to show (null: the card doesn't report it, so it's left out). */

/** The other readings, in Start and diagnostics. */
/** @type {Reading[]} */
export const MORE = [
  ['voltage', () => t('reading.voltage'), (g) => (num(g.live?.core_voltage_mv) ? { text: fmtLive(g.live.core_voltage_mv, 'mV') } : null)],
  ['vram-use', () => t('reading.vramUse'), (g) => { const t = vramText(g.live); return t ? { text: t } : null; }],
  ['mem-load', () => t('reading.memLoad'), (g) => (num(g.live?.mem_load_pct) ? { text: fmtLive(g.live.mem_load_pct, '%'), title: t('memBusy') } : null)],
  ['video', () => t('reading.video'), (g) => { const t = videoText(g.live); return t ? { text: t } : null; }],
  ['pcie-link', () => t('reading.pcieLink'), (g) => {
    const p = pcieText(g.live?.pcie);
    return p ? { text: p.now, sub: p.max ? t('atMost', { max: p.max }) : null } : null;
  }],
  ['base', () => t('reading.base'), (g) => (num(g.live?.base_clock_mhz) ? { text: fmtLive(g.live.base_clock_mhz, 'MHz') } : null)],
  ['sm', () => t('reading.sm'), (g) => (num(g.live?.sm_clock_mhz) ? { text: fmtLive(g.live.sm_clock_mhz, 'MHz'), title: t('smClock') } : null)],
  ['video-clock', () => t('reading.videoClock'), (g) => (num(g.live?.video_clock_mhz) ? { text: fmtLive(g.live.video_clock_mhz, 'MHz'), title: t('videoClock') } : null)],
  ['module-power', () => t('reading.modulePower'), (g) => (num(g.live?.power_module_w) ? { text: fmtLive(g.live.power_module_w, 'W'), title: t('modulePower') } : null)],
  ['mem-power', () => t('reading.memPower'), (g) => (num(g.live?.power_memory_w) ? { text: fmtLive(g.live.power_memory_w, 'W') } : null)],
];

/**
 * One reading: a term and its value, with a line under it.
 * @param {string} key @param {string} label @param {Shown} s
 */
function cell(key, label, s) {
  return html`<div data-k=${key}><dt>${label}</dt><dd title=${s.title || nothing}><span>${s.text}</span>${s.sub
    ? html`<small class="gpu-live-sub">${s.sub}</small>` : nothing}</dd></div>`;
}

/**
 * What the board temperatures' list says of where they are: named by their
 * side of GPU Tweak III's map, placed by the owner, or confirmed.
 * @param {import('../lib/gpu-live.js').BoardTemps} b
 */
function boardHead(b) {
  if (b.confirmed) return t('board.confirmed');
  const n = Object.keys(b.placed).length;
  if (n >= 8) return t('board.placed');
  if (n) return t('board.some', { n });
  return t('board.unconfirmed');
}

/**
 * The other readings, the memory's single sensors and Power Detector+'s board
 * temperatures by name; nothing when the card reports none of them.
 * @param {any} g
 */
export function moreReadings(g) {
  const shown = MORE.map(([k, label, get]) => [k, label(), get(g)]).filter((x) => x[2]);
  const b = pinView(g.power_detector)?.board ?? null;
  const v = vramSensorsOf(g.live);
  if (!shown.length && !b && !v) return nothing;
  return html`${shown.length ? html`<dl class="gpu-live gpu-live-more">${shown.map(([k, label, s]) => cell(/** @type {string} */ (k), /** @type {string} */ (label), /** @type {Shown} */ (s)))}</dl>` : nothing}
    ${v ? html`<div class="gpu-board" data-role="vram-sensors">
      <p class="help gpu-board-head">${t('vramSensors')}</p>
      <dl class="gpu-live gpu-live-more gpu-live-board">${v.each.map((x) => cell(`vram${x.id}`, t('vramSensor', { n: x.id }), { text: fmtLive(x.c, '°C') }))}</dl>
    </div>` : nothing}
    ${b ? html`<div class="gpu-board">
      <p class="help gpu-board-head">${boardHead(b)}</p>
      <dl class="gpu-live gpu-live-more gpu-live-board">${b.sensors.map((x, i) => {
        const spot = b.placed[`w${x.word}`];
        const at = spot ? b.layout?.spots.find((s) => s.name === spot) : null;
        return cell(`board${i}`, `${x.name} · w${x.word}`, {
          text: fmtLive(x.c, '°C'),
          sub: spot ?? undefined,
          title: [`${t('word', { n: x.word })}${x.raw ? ` (${x.raw})` : ''}`, x.side ? '' : t('offMap'), at ? t('placedAt', { name: at.name, place: at.place }) : ''].filter(Boolean).join('; '),
        });
      })}</dl>
    </div>` : nothing}`;
}

/**
 * Why there is no frame rate target, on every card: it is the driver's, not the
 * card's. (Why NVIDIA cards have no voltage is said in their Voltage section.)
 * @param {any} g
 * @returns {string[]}
 */
export function frameRateText(g) {
  return [t('fps.why'), g?.vendor === 'amd' ? t('fps.amd') : g?.vendor === 'nvidia' ? t('fps.nvidia') : t('fps.other')];
}

/**
 * The PCI Express link's health from NVML's counters: one quiet line while no
 * error is counted, the errors since the driver loaded when they stay where they
 * were, and a warning when they rise while the page is open. On cards without
 * the counters it stays in its place, greyed out, and says so.
 * @returns {{ el: HTMLElement, update: (g: any) => void }}
 */
export function pcieBlock() {
  const line = h('p', { class: 'help gpu-pcie-line' });
  const list = h('dl', { class: 'gpu-live gpu-live-more gpu-pcie-list' });
  const el = h('section', { class: 'gpu-pcie', 'aria-label': t('pcie.title') },
    secHead(t('pcie.title')), line, list);
  /** The counts first seen, by counter, for this card. @type {Record<string, number>} */
  let since = {};
  let card = '';
  return {
    el,
    update(g) {
      if (card !== g?.id) { card = g?.id ?? ''; since = {}; }
      const p = pcieHealth(g?.live?.pcie_errors, since);
      if (!p) {
        el.dataset.state = 'none';
        el.dataset.off = '';
        delete el.dataset.tone;
        line.textContent = t('pcie.none');
        list.hidden = true;
        return;
      }
      delete el.dataset.off;
      for (const c of p.counters) if (!(c.id in since) || since[c.id] > c.count) since[c.id] = c.count;
      el.dataset.state = p.state;
      if (p.tone) el.dataset.tone = p.tone; else delete el.dataset.tone;
      const fmt = (/** @type {number} */ n) => formatNumber(n);
      const retrained = p.recoveries ? ` ${t('pcie.retrained', { n: p.recoveries, count: fmt(p.recoveries) })}` : '';
      if (p.state === 'rising') {
        const rising = p.counters.filter((c) => c.error && c.rose > 0).map((c) => `+${fmt(c.rose)} ${c.name}`);
        fill(line, h('strong', { class: p.tone === 'bad' ? 'bad' : 'warning' }, `${t('pcie.rising', { errors: rising.join(', ') })} `), t('pcie.reseat'));
      } else if (p.state === 'steady') {
        fill(line, `${t('pcie.steady', { n: p.errors, count: fmt(p.errors) })}${retrained}`);
      } else {
        fill(line, `${t('pcie.ok')}${retrained}`);
      }
      // The errors that aren't 0 (the link's retraining is in the line above).
      const shown = p.counters.filter((c) => c.count > 0 && c.error);
      const key = shown.map((c) => `${c.id}:${c.count}:${c.rose}`).join('|');
      if (list.dataset.key !== key) {
        list.dataset.key = key;
        fill(list, ...shown.map((c) => h('div', { dataset: c.rose > 0 ? { counter: c.id, rose: 'yes' } : { counter: c.id } },
          h('dt', {}, c.name[0].toUpperCase() + c.name.slice(1)),
          h('dd', {}, h('span', {}, fmt(c.count)), c.rose > 0 ? h('small', { class: 'gpu-live-sub' }, `+${fmt(c.rose)}`) : null))));
      }
      list.hidden = !shown.length;
    },
  };
}

/** Pins above one of ASUS's levels, and what the level means. @param {string} level @param {number[]} pins */
const overText = (level, pins) => {
  const said = { n: pins.length, pins: pins.join(', ') };
  return level === 'critical' ? t('pd.critical', said) : level === 'alert' ? t('pd.alert', said) : t('pd.warning', said);
};
/** A level's name, after a pin's current. @param {string} level */
const levelName = (level) => (level === 'critical' ? t('level.critical') : level === 'alert' ? t('level.alert') : t('level.warning'));

/**
 * ASUS Power Detector+: the six 12V-2x6 pin currents of an ROG Astral card
 * against ASUS's warning (9.2 A) and alert (12.5 A) lines; its board
 * temperatures are on the thermal map. Hidden on other cards.
 * @returns {{ el: HTMLElement, update: (g: any) => void }}
 */
export function powerDetectorPanel() {
  const total = h('span', { class: 'gpu-pd-total' });
  const body = h('div', { class: 'stack' });
  const el = h('section', { class: 'gpu-pd', hidden: true, 'aria-label': 'ASUS Power Detector+' },
    h('div', { class: 'gpu-pd-head' }, secHead('Power Detector+'), total),
    body);
  /** @type {{ bar: HTMLElement, fillEl: HTMLElement, peakEl: HTMLElement, amps: HTMLElement, volts: HTMLElement, label: HTMLElement }[]} */
  let pins = [];
  let chart = /** @type {HTMLElement | null} */ (null);
  /** @type {HTMLElement[]} */
  let marks = [];
  const summary = h('p', { class: 'help gpu-pd-sum' });
  const legend = h('p', { class: 'help' });
  const extra = h('div', { class: 'stack' });

  /** The chart, built for this many pins and lines. @param {number} n @param {number} lines */
  function build(n, lines) {
    pins = Array.from({ length: n }, () => {
      const fillEl = h('i', { class: 'gpu-pd-fill' });
      const peakEl = h('s', { class: 'gpu-pd-peak', title: t('pd.peak') });
      return { bar: h('div', { class: 'gpu-pd-bar' }, fillEl, peakEl), fillEl, peakEl, amps: h('b', {}), volts: h('span', {}), label: h('span', { class: 'gpu-pd-pin' }) };
    });
    marks = Array.from({ length: lines }, () => h('div', { class: 'gpu-pd-mark' }, h('span', {})));
    chart = h('div', { class: 'gpu-pd-chart', role: 'img' }, ...pins.map((p) => p.bar), ...marks);
    const labels = h('div', { class: 'gpu-pd-labels', 'aria-hidden': 'true' }, ...pins.map((p) => h('div', {}, p.amps, p.volts, p.label)));
    fill(body, h('div', { class: 'gpu-pd-main' }, h('div', { class: 'gpu-pd-pins' }, chart, labels)), summary, legend, extra);
    body.dataset.key = `chart:${n}:${lines}`;
  }

  return {
    el,
    update(g) {
      const pd = g?.power_detector;
      el.hidden = !isObj(pd);
      if (!isObj(pd)) return;
      const view = pinView(pd);
      if (!view) {
        total.textContent = '';
        const key = JSON.stringify([pd.state, pd.message, pd.confirmed]);
        if (body.dataset.key === key) return;
        body.dataset.key = key;
        pins = [];
        fill(body, stateNote(pd), cardNotes(pd));
        return;
      }
      if (body.dataset.key !== `chart:${view.pins.length}:${view.marks.length}`) build(view.pins.length, view.marks.length);
      total.textContent = [view.watts !== null ? fmtLive(view.watts, 'W') : null, view.amps !== null ? fmtAmps(view.amps) : null].filter(Boolean).join(' · ');
      view.pins.forEach((p, i) => {
        const ui = pins[i];
        ui.bar.dataset.level = p.level;
        ui.fillEl.style.height = `${(p.fill * 100).toFixed(1)}%`;
        ui.peakEl.hidden = p.peak === null;
        if (p.peak !== null) ui.peakEl.style.bottom = `${(p.peak * 100).toFixed(1)}%`;
        ui.amps.textContent = fmtAmps(p.amps);
        ui.amps.dataset.level = p.level;
        ui.volts.textContent = fmtVolts(p.volts);
        ui.label.textContent = t('pd.pin', { pin: p.pin });
      });
      view.marks.forEach((m, i) => {
        marks[i].style.bottom = `${(m.at * 100).toFixed(1)}%`;
        marks[i].dataset.level = m.level;
        /** @type {HTMLElement} */ (marks[i].firstElementChild).textContent = fmtAmps(m.amps);
      });
      chart?.setAttribute('aria-label', t('pd.currents', { list: view.pins.map((p) => { const said = { pin: p.pin, amps: fmtAmps(p.amps) }; return p.level === 'normal' ? t('pd.pinAmps', said) : t('pd.pinAmpsLevel', { ...said, level: levelName(p.level) }); }).join(', ') }));
      // The worst first: what ASUS would say about it.
      const lead = [];
      if (view.dead.length) lead.push(t('pd.dead', { n: view.dead.length, pins: view.dead.join(', ') }));
      const over = view.pins.filter((p) => p.level !== 'normal' && !view.dead.includes(p.pin));
      if (over.length) {
        const worst = view.level === 'normal' ? 'warning' : view.level;
        lead.push(overText(worst, over.map((p) => p.pin)));
      }
      const top = { amps: fmtAmps(view.highest.amps), pin: view.highest.pin };
      const parts = [view.imbalancePct === null ? t('pd.highest', top)
        : t('pd.highestAbove', { ...top, pct: formatNumber(view.imbalancePct, { minimumFractionDigits: 1, maximumFractionDigits: 1 }) })];
      parts.push(t('pd.sessionMax', { amps: fmtAmps(view.sessionMax) }));
      if (view.inputV !== null) parts.push(t('pd.input', { volts: fmtVolts(view.inputV) }));
      fill(summary, lead.length ? h('strong', { class: view.level }, `${lead.join(' ')} `) : null, parts.join(' · '), '.');
      legend.textContent = t('pd.legend', { warn: fmtAmps(view.levels.warn_a), alert: fmtAmps(view.levels.alert_a), rating: fmtAmps(view.ratingA) });
      const key = JSON.stringify(['notes', pd.confirmed]);
      if (extra.dataset.key !== key) { extra.dataset.key = key; fill(extra, cardNotes(pd)); }
    },
  };
}

/**
 * Why there are no pin readings: experimental drivers are off, reading failed, or
 * the first reading is on its way.
 * @param {any} pd
 */
function stateNote(pd) {
  if (pd.state === 'off') {
    return note([h('span', {}, t('pd.about')), h('span', {}, gpuSaid(pd.message) || t('pd.experimental')),
      h('span', {}, h('a', { href: '#/modules/experimental' }, t('pd.turnOn')))], 'info');
  }
  if (pd.state === 'error') {
    return note([h('strong', {}, t('pd.failed')), h('span', {}, gpuSaid(pd.message) || t('pd.noReason'))], 'warn');
  }
  return h('p', { class: 'help' }, gpuSaid(pd.message) || t('pd.waiting'));
}

/** @param {any} pd */
function cardNotes(pd) {
  return pd.confirmed === false
    ? h('p', { class: 'help' }, pd.card ? t('pd.unreported', { card: pd.card }) : t('pd.unreportedThis'))
    : null;
}

/**
 * The card maker's modes (`card_modes`), one button each. Pressing one hands the
 * mode's id to `pick`, which sets its values on the sliders and applies them.
 * @param {(id: string, button: HTMLButtonElement) => void} pick
 * @returns {{ el: HTMLElement, update: (g: any, keys: string[], blocked: boolean) => void }}
 */
export function cardModeRow(pick) {
  const grid = h('div', { class: 'preset-grid gpu-modes', role: 'group', 'aria-label': t('modes.title') });
  // What the modes are, and where their values come from: behind the heading's "?".
  const help = /** @type {import('../kit/help.js').CdHelp} */ (document.createElement('cd-help'));
  help.label = t('modes.help');
  const head = secHead(t('modes.title'));
  head.append(help);
  const el = h('section', { class: 'gpu-group', hidden: true, dataset: { group: 'modes' } }, head, grid);
  /** @type {Map<string, { b: HTMLButtonElement, sub: HTMLElement }>} */
  const buttons = new Map();
  return {
    el,
    update(g, keys, blocked) {
      const modes = Array.isArray(g?.card_modes) ? g.card_modes.filter((m) => isObj(m) && m.id) : [];
      el.hidden = !modes.length;
      if (!modes.length) return;
      const key = JSON.stringify(modes.map((m) => [m.id, m.name, m.about]));
      if (grid.dataset.key !== key) {
        grid.dataset.key = key;
        buttons.clear();
        fill(grid, ...modes.map((m) => {
          const sub = h('span', { class: 'preset-sub' });
          const b = /** @type {HTMLButtonElement} */ (h('button', { type: 'button', class: 'preset gpu-mode', title: gpuSaid(m.about) || null },
            h('span', { class: 'preset-name' }, gpuSaid(m.name) || m.id), sub));
          b.addEventListener('click', () => pick(m.id, b));
          buttons.set(m.id, { b, sub });
          return b;
        }));
        const sources = [...new Set(modes.map((m) => m.source).filter(Boolean))];
        help.text = [t('modes.about'), ...(sources.length ? [t('modes.source', { sources: sources.map((x) => gpuSaid(x)).join(' ') })] : [])];
      }
      for (const m of modes) {
        const ui = buttons.get(m.id);
        if (!ui || ui.b.classList.contains('busy')) continue;
        ui.sub.textContent = modeText(g, m, keys);
        ui.b.setAttribute('aria-pressed', String(modeIsOn(g, m, keys)));
        ui.b.disabled = blocked;
      }
    },
  };
}

/** Why an NVIDIA card has no voltage to change. */
export const nvidiaNoVoltage = () => t('noVoltage');
