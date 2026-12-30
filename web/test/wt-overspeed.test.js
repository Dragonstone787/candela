import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  aircraftGLimits, aircraftLimits, gText, kmh, limitsFor, limitsSource, machText, overgNow, overgWarningText, overspeedNow,
  warningText,
} from '../js/lib/wt-overspeed.js';

/** War Thunder's `status.info` as the service sends it (see docs/develop/api/games.md). */
const info = (aircraft, extra = {}) => ({
  aircraft,
  overspeed: { warning: 0.95, release: 0.92, on: false },
  limits: { aircraft: 1200, game_version: '2.63.0.5', date: '2026-12-15', file: '/c/war-thunder-limits.json' },
  ...extra,
});
const mig21 = { type: 'mig-21_bis', name: 'MiG-21bis', ias_limit: 1360, mach_limit: 2.2 };

test('numbers as the page shows them', () => {
  assert.equal(kmh(1360), '1,360 km/h');
  assert.equal(kmh(854.6), '855 km/h');
  assert.deepEqual([machText(2.21), machText(2.205), machText(2), machText(0.8000001)], ['2.21', '2.205', '2', '0.8']);
});

test('the aircraft with its limits, or why there is no warning', () => {
  assert.deepEqual(aircraftLimits(info(mig21)), { name: 'MiG-21bis', limits: '1,360 km/h IAS, Mach 2.2', warns: true, why: null });
  const f14 = aircraftLimits(info({ type: 'f_14b', name: 'F-14B', sweep: [[1000, 0.96], [1350, 2], [1500, 2.4]] }));
  assert.equal(f14.limits, '1,000 to 1,500 km/h IAS, Mach 0.96 to 2.4 by wing sweep');
  assert.equal(f14.warns, false);
  assert.match(f14.why, /swept/);
  const unknown = aircraftLimits(info({ type: 'xp-99_prototype', ias: 900, mach: 0.8 }));
  assert.deepEqual([unknown.name, unknown.limits, unknown.warns], ['xp-99_prototype', null, false]);
  assert.match(unknown.why, /^Limits unknown for this aircraft/);
  // Not flying: the hangar, a tank, an older service.
  assert.equal(aircraftLimits(info(null)), null);
  assert.equal(aircraftLimits(null), null);
  assert.equal(aircraftLimits({}), null);
});

test('how close it is, and which limit is nearer', () => {
  // Low down: the airspeed limit.
  const low = overspeedNow(info({ ...mig21, ias: 1310, mach: 1.15, margin: 1310 / 1360 }));
  assert.equal(low.nearer, 'ias');
  assert.equal(low.text, '1,310 km/h IAS: 96 % of its airspeed limit (Mach 1.15: 52 %)');
  assert.ok(Math.abs(low.margin - 0.9632) < 1e-3);
  // High up: the Mach limit at a much lower airspeed.
  const high = overspeedNow(info({ ...mig21, ias: 1090, mach: 2.12, margin: 2.12 / 2.2 }));
  assert.equal(high.nearer, 'mach');
  assert.equal(high.text, 'Mach 2.12: 96 % of its Mach limit (1,090 km/h IAS: 80 %)');
  // The margin is worked out when the service doesn't send it.
  assert.ok(Math.abs(overspeedNow(info({ ...mig21, ias: 1360, mach: 1.2 })).margin - 1) < 1e-9);
  // No speeds (the telemetry not valid) or no limits: nothing to show.
  assert.equal(overspeedNow(info({ ...mig21 })), null);
  assert.equal(overspeedNow(info({ type: 'xp-99_prototype', ias: 900, mach: 0.8 })), null);
  assert.equal(overspeedNow(null), null);
});

test('where the limits come from and where the warning starts', () => {
  assert.equal(limitsSource(info(null)), 'Limits of 1,200 aircraft from /c/war-thunder-limits.json (War Thunder 2.63.0.5, 2026-12-15).');
  const short = info(null, { limits: { aircraft: 3, game_version: '', date: '', file: '/c/war-thunder-limits.json' } });
  assert.equal(limitsSource(short), 'Limits of 3 aircraft from /c/war-thunder-limits.json.');
  assert.equal(limitsSource(null), '');
  const g = info(null, { limits: { aircraft: 1200, with_load: 1180, game_version: '2.63.0.17', date: '2026-12-17', file: '/c/war-thunder-limits.json' } });
  assert.equal(limitsSource(g, true), 'G limits of 1,180 aircraft from /c/war-thunder-limits.json (War Thunder 2.63.0.17, 2026-12-17).');
  assert.equal(limitsSource(g), 'Limits of 1,200 aircraft from /c/war-thunder-limits.json (War Thunder 2.63.0.17, 2026-12-17).');
  // Candela comes without a table: no warnings, and nothing to say.
  const none = info(null, { limits: { aircraft: 0, with_load: 0, game_version: '', date: '', file: '/c/war-thunder-limits.json' } });
  assert.deepEqual([limitsFor(g), limitsFor(short), limitsFor(none), limitsFor(null), limitsSource(none)], ['both', 'speed', '', '', '']);
  assert.equal(warningText(0.95), 'Starts at 95 % of the nearer limit, ends below 92 %.');
  assert.equal(warningText(0.9), 'Starts at 90 % of the nearer limit, ends below 87 %.');
});

test('the over-G warning: the G limits, how close it is, where it starts', () => {
  assert.deepEqual([gText(11.94), gText(-6.8), gText(13)], ['11.9 G', '-6.8 G', '13.0 G']);
  const pulling = { ...mig21, g: 11.9, g_limit: [-7.4, 13.1], g_margin: 11.9 / 13.1 };
  assert.deepEqual(aircraftGLimits(info(pulling)), { name: 'MiG-21bis', limits: '-7.4 G to 13.1 G with the fuel left', warns: true, why: null });
  assert.deepEqual(overgNow(info(pulling)), { margin: 11.9 / 13.1, text: '11.9 G: 91 % of the 13.1 G its wings take pulling' });
  // Pushing counts against the negative limit; the margin is worked out when it isn't sent.
  const pushing = overgNow(info({ ...mig21, g: -6.8, g_limit: [-7.4, 13.1] }));
  assert.equal(pushing?.text, '-6.8 G: 92 % of the -7.4 G its wings take pushing');
  assert.ok(Math.abs((pushing?.margin ?? 0) - 6.8 / 7.4) < 1e-9);
  // Unknown: no warning, and why.
  const unknown = aircraftGLimits(info({ type: 'xp-99_prototype', g: 3 }));
  assert.deepEqual([unknown?.limits, unknown?.warns], [null, false]);
  assert.match(unknown?.why || '', /unknown/);
  assert.match(aircraftGLimits(info({ ...mig21 }))?.why || '', /doesn’t give its G-load/);
  assert.equal(overgNow(info({ ...mig21, g: 3 })), null, 'no limit');
  assert.equal(overgNow(info({ ...mig21, g_limit: [-7, 13] })), null, 'no G-load');
  assert.equal(aircraftGLimits(null), null);
  assert.equal(overgWarningText(0.9), 'Starts at 90 % of what the wings take, ends below 87 %.');
});
