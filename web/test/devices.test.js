// The Devices page's tabs (pages/devices/model.js): which tabs each kind of
// device has (only those with something in them), in what order, where the
// group of how it is set up starts, and which tab an address opens; the one
// rule for what Candela lights (isLit), the one rule of a row's fact, and
// which states the page header shows a badge for (usualState).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { FOUND_KEPT, foundKey, putAway, stillNamed } from '../js/lib/devices.js';
import { batteryOf, canReconnect, canUsbReset, connectionText, groupOf, headFacts, isLit, needsAttention, openingTab, promises, rowFact, rowValue, screenTrouble, setupStart, stateOf, stillOnly, tabFor, TABS, tabsOf, updateRate, usbPowerSavingOn, usualState } from '../js/pages/devices/model.js';

/** A zone of `n` LEDs. @param {number} n */
const zone = (n) => ({ name: 'All', led_count: n });
/** A device of `GET /api/devices`, of a kind. @param {string} kind @param {any} [more] */
const device = (kind, more = {}) => ({ id: `virtual:${kind}`, name: kind, info: { kind, driver: 'virtual' }, zones: [zone(24)], options: [], fan_channels: [], ...more });
/** Its option groups, as the page finds them. @param {any} d @param {string} g */
const groups = (d, g) => (d.options || []).some((/** @type {any} */ o) => o.group === g);

test('each kind of device has the tabs with something in them, what it does first', () => {
  const kinds = {
    keyboard: [device('keyboard'), {}],
    'fan hub': [device('fan', { fan_channels: [{ id: 'p1', kind: 'fan', name: 'Port 1' }] }), { fans: true }],
    'AIO with a screen': [device('cooler', { fan_channels: [{ id: 'pump', kind: 'pump', name: 'Pump' }] }), { fans: true, screen: true }],
    'graphics card': [device('gpu'), {}],
    'memory stick': [device('memory', { setup: { slot: 'A2' } }), {}],
    mouse: [device('mouse', { options: [{ key: 'dpi', group: 'mouse', type: 'number', value: 1600 }] }), {}],
    headset: [device('headset', { options: [{ key: 'sidetone', group: 'audio', type: 'number', value: 3 }] }), {}],
    microphone: [device('other', { info: { kind: 'other', driver: 'elgato_wave' }, zones: [], options: [{ key: 'gain', group: 'audio', type: 'number', value: 3 }] }), {}],
    'fan controller without LEDs': [device('fan', { zones: [], fan_channels: [{ id: 'p1', kind: 'fan', name: 'Port 1' }] }), { fans: true }],
    'power supply without LEDs': [device('power_supply', { zones: [] }), {}],
    'strip of a length to set': [device('led_strip', { zones: [{ name: 'Strip', led_count: 0, resizable: [0, 300] }] }), {}],
  };
  /** @type {Record<string, string[]>} */
  const got = {};
  for (const [name, [d, ctx]] of Object.entries(kinds)) got[name] = tabsOf(d, { ...ctx, groups });
  assert.deepEqual(got, {
    keyboard: ['lighting', 'layout', 'settings', 'about'],
    'fan hub': ['lighting', 'fans', 'layout', 'settings', 'about'],
    'AIO with a screen': ['lighting', 'fans', 'screen', 'layout', 'settings', 'about'],
    'graphics card': ['lighting', 'layout', 'settings', 'about'],
    'memory stick': ['lighting', 'layout', 'settings', 'about'],
    mouse: ['lighting', 'mouse', 'layout', 'settings', 'about'],
    headset: ['lighting', 'headset', 'layout', 'settings', 'about'],
    microphone: ['audio', 'settings', 'about'],
    'fan controller without LEDs': ['fans', 'settings', 'about'],
    'power supply without LEDs': ['settings', 'about'],
    'strip of a length to set': ['lighting', 'layout', 'settings', 'about'],
  });
  // A screen of its own (no device behind it).
  assert.deepEqual(tabsOf(null, { screen: true }), ['screen', 'about']);
  assert.deepEqual(tabsOf(null, {}), []);
  // One that can look for what is plugged into it has LED layout (Zones has Detect), LEDs or not.
  assert.deepEqual(tabsOf(device('fan', { zones: [], fan_channels: [{ id: 'p1' }] }), { fans: true, detect: true, groups }), ['fans', 'layout', 'settings', 'about']);
  // A device that only runs its built-in effects: Lighting for them, but nothing to lay out.
  assert.deepEqual(tabsOf(device('other', { capabilities: { output: { type: 'effects_only' } }, options: [{ key: 'effect', group: 'lighting' }] }), { groups }),
    ['lighting', 'settings', 'about']);
  // A keyboard has its key test on the PC Candela runs on, after what it does; elsewhere, and other devices, not.
  assert.deepEqual(tabsOf(device('keyboard'), { here: true, groups }), ['lighting', 'keytest', 'layout', 'settings', 'about']);
  assert.deepEqual(tabsOf(device('keyboard', { zones: [] }), { here: true, groups }), ['keytest', 'settings', 'about'], 'one without lights too');
  assert.deepEqual(tabsOf(device('mouse'), { here: true, groups }), ['lighting', 'layout', 'settings', 'about']);
  // Fan control turned off (an older service), or no channels: no Fans tab.
  assert.deepEqual(tabsOf(device('fan', { fan_channels: [{ id: 'p1' }] }), { fans: false, groups }), ['lighting', 'layout', 'settings', 'about']);
});

test('the tabs’ names are short, every one in the order of TABS', () => {
  assert.deepEqual(Object.values(TABS), ['Overview', 'Lighting', 'Fans', 'Screen', 'Mouse', 'Headset', 'Microphone', 'Key test', 'LED layout', 'Settings', 'About']);
  for (const name of Object.values(TABS)) assert.ok(name.length <= 10, name);
  const order = Object.keys(TABS);
  const all = tabsOf(device('keyboard', { page: { picture: null, sections: [] }, options: [{ group: 'mouse' }, { group: 'audio' }] }), { fans: true, screen: true, here: true, groups });
  assert.deepEqual([...all].sort((a, b) => order.indexOf(a) - order.indexOf(b)), all);
});

test('how it is set up starts a group after what it does, not on its own', () => {
  assert.equal(setupStart(['lighting', 'fans', 'screen', 'layout', 'settings', 'about']), 'layout');
  assert.equal(setupStart(['fans', 'settings', 'about']), 'settings');
  assert.equal(setupStart(['screen', 'about']), 'about');
  assert.equal(setupStart(['settings', 'about']), '', 'nothing before it: no line');
  assert.equal(setupStart([]), '');
});

test('the tab an address opens: its own, an earlier name of it, the one open last, or the first', () => {
  const tabs = ['lighting', 'fans', 'layout', 'settings', 'about'];
  assert.equal(tabFor('fans', tabs), 'fans');
  assert.equal(tabFor('zones', tabs), 'layout', 'earlier addresses keep working');
  assert.equal(tabFor('options', tabs), 'settings');
  assert.equal(tabFor('screen', tabs), 'lighting', 'a tab it lacks: its first');
  assert.equal(tabFor(undefined, []), 'about');
  // An address with a tab opens that tab, whatever was open last.
  assert.equal(openingTab('about', 'fans', tabs), 'about');
  assert.equal(openingTab('screen', 'fans', tabs), 'lighting');
  // Without one: the tab open on it last, if it still has it.
  assert.equal(openingTab(undefined, 'fans', tabs), 'fans');
  assert.equal(openingTab('', 'calibration', tabs), 'settings');
  assert.equal(openingTab(undefined, 'screen', tabs), 'lighting', 'one it no longer has: its first');
  assert.equal(openingTab(undefined, '', tabs), 'lighting');
});

test('one rule for what Candela lights: LEDs or zones of a length to set, drawn and sent by Candela, whatever it does now', () => {
  assert.equal(isLit(device('keyboard')), true);
  assert.equal(isLit(device('motherboard', { zones: [{ name: 'ARGB 1', led_count: 0, resizable: [0, 120] }] })), true, 'a board with headers of no LEDs yet');
  assert.equal(isLit(device('power_supply', { zones: [] })), false);
  assert.equal(isLit(device('other', { capabilities: { output: { type: 'effects_only' } } })), false, 'only its built-in effects');
  assert.equal(isLit(device('keyboard', { enabled: false, in_engine: false })), true, 'turned off or handed back: still lit, its controls stay where they are');
  assert.equal(isLit(null), false);
});

test('a stopped fan isn’t hidden behind an average: speeds far apart as their range, and how many stand still', () => {
  const on = { enabled: true, status: { state: 'running' } };
  const fan = (/** @type {number} */ rpm, /** @type {string} */ state = 'ok', fans = 1) => ({ kind: 'fan', fans, rpm, state });
  const hub = device('fan', { ...on });
  assert.equal(rowValue(hub, { chans: [fan(1300), fan(1350), fan(1400)] }), '1,350 rpm', 'close together: their average');
  const blocked = [fan(1350, 'ok', 6), fan(0, 'stalled')];
  assert.equal(rowValue(hub, { chans: [fan(600), fan(1400)] }), '600–1,400 rpm');
  assert.equal(rowFact(hub, { chans: blocked }), '7 fans · 1 of 7 stands still');
  assert.equal(rowFact(hub, { chans: [fan(0, 'ok', 2), fan(900)] }), '3 fans', 'one that may stop on purpose stays quiet');
});

test('a row says how many of what it drives (fans, else keys, else LEDs) and a mode other than Linked; the header the same facts for every device', () => {
  const on = { enabled: true, status: { state: 'running' } };
  const chans = [{ kind: 'pump' }, { kind: 'fan', fans: 3 }];
  assert.equal(rowFact(device('cooler', { ...on, zones: [zone(12), zone(24)] }), { chans }), '3 fans');
  assert.equal(rowFact(device('fan', { ...on }), { chans: [{ kind: 'fan', fans: 4 }, { kind: 'fan', fans: 3 }] }), '7 fans');
  // A keyboard counts the LEDs that have a key's name, else its zones of one light each, else its LEDs.
  const keys = (/** @type {number} */ n) => ({ name: 'Keys', led_count: n, led_names: Array.from({ length: n }, (_, i) => `K${i}`) });
  assert.equal(rowFact(device('keyboard', { ...on, zones: [keys(104)] }), { mode: 'own' }), '104 keys · This device only');
  assert.equal(rowFact(device('keyboard', { ...on, zones: [keys(104), { name: 'Light bar', led_count: 22, led_names: [] }] }), {}), '104 keys', 'a light bar is no keys');
  assert.equal(rowFact(device('keyboard', { ...on, zones: [zone(1), zone(1), zone(1), zone(1)] }), {}), '4 zones');
  assert.equal(rowFact(device('keyboard', { ...on, zones: [zone(126)] }), {}), '126 LEDs');
  assert.equal(rowFact(device('gpu', { ...on }), { mode: 'off' }), '24 LEDs · Lights off');
  assert.equal(rowFact(device('motherboard', { ...on, zones: [] }), { mode: 'linked' }), 'Motherboard');
  assert.equal(rowFact(device('gpu', { enabled: false }), {}), 'Turned off');
  // Maker · kind, connection, LEDs: no product, firmware or battery (About and the chips have those).
  const mouse = device('mouse', { ...on, source: 'hid', zones: [zone(1)], info: { kind: 'mouse', vendor: 'ASUS', firmware: '1.2' }, battery: { percent: 80 } });
  assert.deepEqual(headFacts(mouse), ['ASUS · Mouse', 'USB', '1 LED']);
});

test('turning off USB power saving is offered only while the service says it is on', () => {
  const hub = (/** @type {any} */ usb) => device('controller', { info: { kind: 'controller', driver: 'corsair_lighting_node' }, usb_power_saving: usb });
  /** @type {Record<string, any>} */
  const cases = {
    on: hub({ on: true }),
    off: hub({ on: false }),
    'not applicable': hub(null),
    'older service': device('controller'),
  };
  /** @type {Record<string, boolean>} */
  const got = {};
  for (const [name, d] of Object.entries(cases)) got[name] = usbPowerSavingOn(d);
  assert.deepEqual(got, { on: true, off: false, 'not applicable': false, 'older service': false });
});

test('Reset is offered only for a hub that stopped answering where its USB connection can be reset', () => {
  const hub = (/** @type {any} */ usb, /** @type {any} */ health = 'not_answering', /** @type {any} */ more = {}) =>
    device('led_strip', { enabled: true, status: { state: 'error', health, error: 'It hangs.' }, usb_reset: usb, ...more });
  const can = { automatic: false, running: false };
  assert.equal(canUsbReset(hub(can)), true);
  assert.equal(canUsbReset(hub({ ...can, running: true })), false);
  assert.equal(canUsbReset(hub(null)), false);
  assert.equal(canUsbReset(hub(can, 'connected')), false);
  assert.equal(canUsbReset(hub(can, 'not_answering', { enabled: false })), false);
  // The service's message says what to do then; elsewhere the hint does.
  assert.equal(stateOf(hub(can)).hint, '');
  assert.match(stateOf(hub(null)).hint, /Unplug/);
});

test('the header shows a badge only for a state that isn’t the usual one', () => {
  const on = (/** @type {any} */ more = {}) => device('keyboard', { enabled: true, status: { state: 'running', health: 'connected' }, ...more });
  /** @type {Record<string, any>} */
  const states = {
    running: on(),
    'turned off': on({ enabled: false }),
    'handed back': on({ handed_back: { since: new Date().toISOString(), by: 'user', with: [] } }),
    'paused for a game': on({ paused: true }),
    'not answering': on({ status: { state: 'error', error: 'timeout' } }),
    starting: on({ status: { state: 'starting' } }),
  };
  /** @type {Record<string, [string, boolean]>} */
  const got = {};
  for (const [name, d] of Object.entries(states)) { const st = stateOf(d); got[name] = [st.label, usualState(st)]; }
  assert.deepEqual(got, {
    running: ['Running', true],
    'turned off': ['Turned off', false],
    'handed back': ['Handed back', false],
    'paused for a game': ['Paused for a game', false],
    'not answering': ['Not responding', false],
    starting: ['Starting', false],
  });
});

test('a device a game holds still says so on its page, in its tile and in its row', () => {
  const d = device('gpu', { enabled: true, held: true, status: { state: 'running', health: 'connected' } });
  const st = stateOf(d);
  assert.deepEqual([st.label, st.tone, usualState(st)], ['Held still: a game runs', '', false]);
  assert.match(st.why, /A game runs/);
  assert.equal(rowFact(d), 'Held still: a game runs');
  assert.notEqual(rowFact({ ...d, held: false }), 'Held still: a game runs');
  // What is wrong, or that it is off, comes first.
  assert.equal(rowFact({ ...d, enabled: false }), 'Turned off');
  assert.notEqual(rowFact({ ...d, status: { state: 'error', health: 'failed', error: 'gone' } }), 'Held still: a game runs');
});

test('reconnect is offered for a device reconnecting, given up or failing, not for one that stopped answering', () => {
  const on = (/** @type {any} */ status) => device('gpu', { enabled: true, status: { state: 'running', health: 'connected', ...status } });
  /** @type {Record<string, any>} */
  const cases = {
    running: on({}),
    reconnecting: on({ state: 'error', health: 'reconnecting', retry_in_s: 30 }),
    'given up': on({ state: 'error', health: 'failed' }),
    'refusing writes': on({ error: 'the driver refused the write' }),
    'not answering': on({ state: 'error', health: 'not_answering' }),
    'turned off': device('gpu', { enabled: false, status: { state: 'error', health: 'failed' } }),
    'handed back': device('gpu', { enabled: true, handed_back: { since: new Date().toISOString(), by: 'user', with: [] }, status: { state: 'stopped', health: 'off' } }),
  };
  /** @type {Record<string, boolean>} */
  const got = {};
  for (const [name, d] of Object.entries(cases)) got[name] = canReconnect(d);
  assert.deepEqual(got, {
    running: false, reconnecting: true, 'given up': true, 'refusing writes': true,
    'not answering': false, 'turned off': false, 'handed back': false,
  });
});

test('a running device with a warning from its driver needs a look, on its page and in the list', () => {
  const warning = 'Bound to the controller but reports channel 20 and receiver slot 20; Candela is putting it back.';
  const d = device('fan', { enabled: true, status: { state: 'running', health: 'connected', warning } });
  const st = stateOf(d);
  assert.deepEqual([st.label, st.tone, st.why, usualState(st)], ['Needs a look', 'warn', warning, false]);
  assert.equal(needsAttention(d), true);
  assert.equal(groupOf(d), 'attention');
  // Gone once the driver says nothing more, and never for a device turned off.
  assert.equal(needsAttention(device('fan', { enabled: true, status: { state: 'running', warning: ' ' } })), false);
  assert.equal(needsAttention(device('fan', { enabled: false, status: { state: 'running', warning } })), false);
});

test('a device that only takes still colours is lit, has no update rate, and isn’t said to save nothing', () => {
  const on = { enabled: true, source: 'smbus', status: { state: 'running', fps: 0 }, facts: { memory: 'never' } };
  const lamp = device('gpu', { ...on, capabilities: { output: { type: 'still', min_interval_ms: 2000 } } });
  const card = device('gpu', { ...on, capabilities: { output: { type: 'live', max_fps: 30 } } });
  assert.equal(stillOnly(lamp), true);
  assert.equal(isLit(lamp), true);
  assert.deepEqual(tabsOf(lamp), tabsOf(card));
  assert.equal(updateRate(lamp), null);
  assert.equal(updateRate(card)?.method, 'still', 'one drawn live says when it stands still');
  assert.match(promises(lamp).does[0], /still colours only/);
  const effects = (/** @type {string[]} */ own) => promises({ ...lamp, still: { shows: 'colour', effects: own, plays: null } }).does.filter((s) => /built in/.test(s)).length;
  assert.deepEqual([effects([]), effects(['Breathing'])], [0, 1], 'one with effects of its own is switched between them');
  assert.ok(!promises(lamp).never.some((/** @type {string} */ s) => /memory/.test(s)), 'it may save every colour');
  assert.ok(promises(card).never.some((/** @type {string} */ s) => /memory/.test(s)));
  const alive = (/** @type {any} */ d) => promises({ ...d, capabilities: { ...d.capabilities, keepalive_ms: 2000 } }).does.some((s) => /sign of life/.test(s));
  assert.deepEqual([alive(card), alive(lamp)], [true, false], 'one that keeps its lighting is only asked whether it is there');
  for (const d of [card, null, undefined]) assert.equal(stillOnly(d), false);
});

test('a wired hub running effects of its own says so, and isn’t taken for a radio', () => {
  const hub = device('fan', {
    enabled: true,
    source: 'hid',
    capabilities: { output: { type: 'live', max_fps: 30 } },
    status: { state: 'running', fps: 0, playback: { mode: 'builtin', what: 'breathing on port 1', fps: 0 } },
  });
  const rate = updateRate(hub);
  assert.equal(rate?.method, 'builtin');
  assert.match(String(rate?.text), /^Runs breathing on port 1 by itself: smooth, but on its own clock/);
  assert.equal(connectionText(hub), 'USB');
  assert.ok(!promises(hub).does.some((/** @type {string} */ s) => /radio/.test(s)));
  // A wireless cluster's loop is still a radio's.
  const fans = device('fan', { enabled: true, source: 'hid', status: { state: 'running', playback: { mode: 'loop', frames: 40, period_s: 2, fps: 20, seamless: false } } });
  assert.equal(connectionText(fans), 'Wireless');
  assert.equal(updateRate(fans)?.method, 'loop');
});

test('the connection and the promises on About are only what the driver states', () => {
  const said = (/** @type {any} */ d) => [...promises(d).does, ...promises(d).never].join(' ');
  // A product called wireless on its cable, one on its receiver, one nothing is known of.
  const mouse = (/** @type {any} */ facts) => device('mouse', { enabled: true, source: 'hid', info: { name: 'Aerox 3 Wireless', kind: 'mouse' }, ...(facts ? { facts } : {}) });
  assert.equal(connectionText(mouse({ link: 'cable' })), 'USB');
  assert.equal(connectionText(mouse({ link: 'receiver' })), 'Wireless');
  assert.equal(connectionText(mouse(null)), 'USB', 'the name is no reason to say wireless');
  assert.equal(connectionText(mouse({ link: 'bluetooth' })), 'Bluetooth');
  // An air cooler reads no coolant; a maker's package may update the firmware.
  const cooler = (/** @type {any} */ facts) => device('cooler', { enabled: true, source: 'hid', info: { kind: 'cooler' }, facts });
  assert.doesNotMatch(said(cooler({ firmware: 'never' })), /coolant/);
  assert.match(said(cooler({ coolant: true })), /coolant temperature/);
  assert.doesNotMatch(said(cooler({})), /firmware/);
  assert.match(said(cooler({ firmware: 'never' })), /Never updates its firmware/);
  // Whether it never writes to its memory isn't read out of a sentence.
  const sleepy = { sleep: { choices: { note: 'Kept in its flash.' } } };
  assert.doesNotMatch(said({ ...cooler({ memory: 'when_asked' }), ...sleepy }), /memory/);
  assert.match(said(cooler({ memory: 'never' })), /Never writes to the device’s memory/);
});

test('a screen that cannot show what was chosen needs attention, in amber, also as part of its device', () => {
  const l = { enabled: true, device_off: false, settings: { mode: 'dashboard' }, unavailable_modes: [{ mode: 'dashboard', needs: 'streaming_firmware' }] };
  assert.deepEqual(screenTrouble(l), { label: 'Needs a look', tone: 'warn', why: 'Needs the streaming firmware', hint: '' });
  assert.equal(screenTrouble({ ...l, unavailable_modes: [{ mode: 'dashboard', needs: 'not_offered' }] })?.why, 'Not available on this screen now');
  // Something else was chosen, nothing is missing, or it is off or handed back: no trouble.
  for (const more of [{ settings: { mode: 'wallpaper' } }, { unavailable_modes: [] }, { unavailable_modes: undefined }, { enabled: false }, { device_off: true }, { handed_back: { since_ms: 1 } }]) {
    assert.equal(screenTrouble({ ...l, ...more }), null, JSON.stringify(more));
  }
  const d = device('motherboard', { enabled: true, status: { state: 'running' } });
  assert.deepEqual([needsAttention(d), needsAttention(d, l)], [false, true]);
  assert.deepEqual([groupOf(d), groupOf(d, l)], ['components', 'attention']);
  assert.equal(rowFact(d, { lcd: l }), 'Needs the streaming firmware');
  assert.equal(needsAttention({ ...d, enabled: false }, l), false);
});

test('a panel Candela stopped trying needs attention, with why; while it is still tried, or off, it doesn’t', () => {
  const l = (/** @type {any} */ tries, more = {}) => ({ enabled: true, status: { state: 'error', tries: { count: 10, limit: 10, stopped: true, reason: 'no_answer', ...tries } }, ...more });
  const d = device('motherboard', { enabled: true, status: { state: 'running' } });
  const why = Object.fromEntries(['armoury_crate', 'not_found', 'not_opened', 'no_answer'].map((reason) => [reason, screenTrouble(l({ reason }))?.why]));
  assert.deepEqual(why, { armoury_crate: 'Armoury Crate is running', not_found: 'It isn’t found', not_opened: 'It can’t be opened', no_answer: 'It doesn’t answer' });
  assert.deepEqual([groupOf(d, l({})), rowFact(d, { lcd: l({}) })], ['attention', 'Its screen stopped']);
  assert.equal(needsAttention(d, l({ stopped: false, count: 3 })), false);
  for (const more of [{ enabled: false }, { device_off: true }, { handed_back: { since_ms: 1 } }]) assert.equal(screenTrouble(l({}, more)), null, JSON.stringify(more));
});

test('the "Found …" notes: what is put away is kept by device, each once, the oldest going first', () => {
  const off = { module: 'corsair_lcd', module_name: 'Corsair LCD', vendor: 'Corsair', name: 'iCUE H150i LCD' };
  assert.equal(foundKey.off(off), 'off:corsair_lcd|Corsair|iCUE H150i LCD');
  assert.equal(foundKey.off({ module: 'x', name: 'Y' }), 'off:x||Y', 'no maker');
  assert.equal(foundKey.exp('Galahad II'), 'exp:Galahad II');
  const kept = putAway(null, [foundKey.off(off), foundKey.exp('Galahad II')]);
  assert.deepEqual(kept, ['off:corsair_lcd|Corsair|iCUE H150i LCD', 'exp:Galahad II']);
  // Put away again: once, now the newest.
  assert.deepEqual(putAway(kept, ['off:corsair_lcd|Corsair|iCUE H150i LCD']), ['exp:Galahad II', 'off:corsair_lcd|Corsair|iCUE H150i LCD']);
  assert.deepEqual(putAway(['a', 7, 'b'], ['c', 'c']), ['a', 'b', 'c'], 'only strings, each once');
  const many = putAway([], Array.from({ length: 400 }, (_, i) => `exp:${i}`));
  assert.equal(many.length, FOUND_KEPT);
  assert.equal(many[0], 'exp:100', 'the oldest went');
  assert.deepEqual(putAway(['a', 'b', 'c'], ['d'], 3), ['b', 'c', 'd']);
  // A note names what isn't put away, whatever the browser kept.
  assert.deepEqual(stillNamed(['Galahad II', 'Q6 HE 8K'], kept, foundKey.exp), ['Q6 HE 8K']);
  assert.deepEqual(stillNamed([off], kept, foundKey.off), []);
  assert.deepEqual(stillNamed([off], 'nonsense', foundKey.off), [off]);
});

test('a battery charging at a level that can’t be told has no number', () => {
  assert.deepEqual(batteryOf(/** @type {any} */ ({ battery: { percent: null, charging: true } })), { percent: null, charging: true });
  assert.deepEqual(batteryOf(/** @type {any} */ ({ battery: { percent: 80, charging: false } })), { percent: 80, charging: false });
  assert.equal(batteryOf(/** @type {any} */ ({ battery: { percent: null, charging: false } })), null);
  assert.equal(batteryOf(/** @type {any} */ ({ battery: null })), null);
});
