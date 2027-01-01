// @ts-check
// The graphics cards of the Performance page, moving with the rest of the made-up PC:
// its two NVIDIA cards are the ones the hardware monitor reads (pc.js); the AMD ones,
// there to show what Candela offers for them, idle.

import { round, wander } from './pc.js';

/**
 * Puts the moment's values into a card of `GET /api/gpu`.
 * @param {any} card @param {Record<string, number>} readings  By id, as pc.js gives them. @param {number} t  Seconds since 1970.
 */
export function moveCard(card, readings, t) {
  const live = card.live, id = card.part?.replace('gpu:', 'nvml/'), known = readings[`${id}/temp`] !== undefined;
  const read = (/** @type {string} */ what, /** @type {number} */ other) => (known ? readings[`${id}/${what}`] : other);
  const idle = round(1.5 + wander(t, card.id.length + card.name.length, 25), 1);
  const load = read('load', Math.max(0, idle)), temp = read('temp', round(41 + 0.4 * wander(t, 31, 60), 0.1)), power = read('power', round(73 + 1.5 * wander(t, 32, 20), 0.1));
  const warmer = temp - live.temp_c, clock = read('clock_graphics', live.core_clock_mhz);
  const put = (/** @type {Record<string, number>} */ values) => { for (const [k, v] of Object.entries(values)) if (live[k] !== null && live[k] !== undefined) live[k] = v; };
  put({
    load_pct: load, temp_c: temp, power_w: power, core_clock_mhz: clock, sm_clock_mhz: clock - 30, video_clock_mhz: round(clock * 0.6, 15),
    core_voltage_mv: known ? round(875 + load * 1.7, 5) : live.core_voltage_mv, mem_load_pct: round(load * 0.42, 1),
    hotspot_c: round(temp + 10.7, 0.1), vram_temp_c: round(temp + (known ? 3 + load * 0.12 : 12), 0.1), vram_used_mb: round(read('vram_used', 1.8) * 1024, 1),
    fan_percent: read('fan1', live.fan_percent), fan_rpm: read('fan1_rpm', live.fan_rpm),
  });
  // The memory's single sensors move with its figure, the hottest of them being it.
  const each = Array.isArray(live.vram_sensors) ? live.vram_sensors : [];
  if (each.length && typeof live.vram_temp_c === 'number') {
    const by = live.vram_temp_c - Math.max(...each.map((/** @type {any} */ x) => x.c));
    for (const x of each) x.c = round(x.c + by, 0.1);
  }
  if (live.pcie && known) live.pcie.generation = load > 20 ? live.pcie.max_generation : 1;
  for (const [i, fan] of (live.fans ?? []).entries()) if (known) Object.assign(fan, { percent: readings[`${id}/fan${i + 1}`], rpm: readings[`${id}/fan${i + 1}_rpm`] });
  const cable = card.power_detector;
  if (!cable) return card;
  const watts = power * 0.95, amps = watts / cable.input_v;
  for (const [i, pin] of cable.pins.entries()) {
    const a = round((amps / cable.pins.length) * (0.95 + i * 0.02), 0.01);
    Object.assign(pin, { amps: a, max_amps: a, watts: round(a * pin.volts, 0.1), level: a >= cable.levels.warn_a ? 'warn' : 'normal' });
  }
  const top = Math.max(...cable.pins.map((/** @type {any} */ p) => p.amps));
  Object.assign(cable, { amps: round(amps, 0.1), watts: round(watts, 1), total_w: round(power, 1), max_amps: top, level: top >= cable.levels.warn_a ? 'warn' : 'normal' });
  const map = cable.thermal_map;
  if (map) {
    for (const side of ['bottom', 'centre', 'left', 'right', 'top']) map[side] = round(map[side] + warmer, 0.1);
    map.fan_rpm = live.fans?.[1]?.rpm ?? map.fan_rpm;
  }
  for (const w of cable.board?.words ?? []) {
    w.c = round(w.c + warmer, 0.1);
    w.raw = `0x${Math.round(w.c * 10).toString(16).padStart(4, '0')}`;
  }
  return card;
}

/** What the stability test's page shows of a card: a few of the same values. @param {any} card  Moved already. */
export const testReading = ({ live }) => ({
  at_ms: 0, clock_mhz: live.core_clock_mhz, hotspot_c: live.hotspot_c, load_pct: live.load_pct, mem_clock_mhz: live.mem_clock_mhz,
  mem_temp_c: live.vram_temp_c, power_w: live.power_w, temp_c: live.temp_c, voltage_mv: live.core_voltage_mv,
});
