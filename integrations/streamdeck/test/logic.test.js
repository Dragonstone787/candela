import assert from 'node:assert/strict';
import test from 'node:test';
import { dialAction, dialFeedback, face, fit, keySvg, layout, pressAction, svgUrl, wantedSensors } from '../src/logic.js';

const VIEW = {
  lighting: true,
  brightness: 0.6,
  profile: 'Gaming',
  profiles: ['Calm', 'Gaming'],
  cooling: 'quiet',
  sensors: [
    { name: 'cpu.temp', label: 'CPU', value: 54, unit: '°C', text: '54 °C' },
    { name: 'coolant', label: 'Coolant', value: null, unit: '°C', text: '–' },
  ],
};

test('a key asks Candela for what it is set to do', () => {
  assert.deepEqual(pressAction('lighting', {}), { action: 'lighting_toggle' });
  assert.deepEqual(pressAction('lighting', { mode: 'on' }), { action: 'lighting_on' });
  assert.deepEqual(pressAction('lighting', { mode: 'off' }), { action: 'lighting_off' });
  assert.deepEqual(pressAction('brightness', {}), { action: 'brightness_up' });
  assert.deepEqual(pressAction('brightness', { mode: 'down' }), { action: 'brightness_down' });
  assert.deepEqual(pressAction('brightness', { mode: 'set', value: 40 }), { action: 'brightness', value: 0.4 });
  assert.deepEqual(pressAction('brightness', { mode: 'set' }), { action: 'brightness', value: 0.5 });
  assert.deepEqual(pressAction('brightness', { mode: 'set', value: 250 }), { action: 'brightness', value: 1 });
  // 0 % is the lighting off, so it comes back on at the brightness it had.
  assert.deepEqual(pressAction('brightness', { mode: 'set', value: 0 }), { action: 'lighting_off' });
  assert.deepEqual(pressAction('profile', {}), { action: 'profile_next' });
  assert.deepEqual(pressAction('profile', { mode: 'previous' }), { action: 'profile_previous' });
  assert.deepEqual(pressAction('profile', { mode: 'pick', name: 'Calm' }), { action: 'profile', name: 'Calm' });
  assert.equal(pressAction('profile', { mode: 'pick' }), null, 'no profile chosen yet');
  assert.deepEqual(pressAction('cooling', {}), { action: 'cooling_cycle' });
  assert.deepEqual(pressAction('cooling', { preset: 'performance' }), { action: 'cooling', preset: 'performance' });
  assert.deepEqual(pressAction('cooling', { preset: 'turbo' }), { action: 'cooling_cycle' });
  assert.equal(pressAction('value', { sensor: 'cpu.temp' }), null, 'a value key only shows');
});

test('a dial turns the brightness in steps of 5 % and turns it off at 0', () => {
  assert.deepEqual(dialAction(0.6, 2), { action: 'brightness', value: 0.7 });
  assert.deepEqual(dialAction(0.6, -1), { action: 'brightness', value: 0.55 });
  assert.deepEqual(dialAction(0.1, -5), { action: 'lighting_off' });
  assert.deepEqual(dialAction(0, 1), { action: 'brightness', value: 0.05 });
  assert.equal(dialAction(1, 3), null, 'already full');
  assert.equal(dialAction(0, -1), null, 'already off');
});

test('keys show the state they change', () => {
  assert.deepEqual(face('lighting', {}, VIEW), { label: 'Lighting', text: 'On', bar: 60, lit: true, dim: false });
  assert.deepEqual(face('lighting', {}, { ...VIEW, lighting: false, brightness: 0 }), {
    label: 'Lighting',
    text: 'Off',
    bar: null,
    lit: false,
    dim: false,
  });
  assert.equal(face('brightness', {}, VIEW).text, '60 %');
  assert.equal(face('brightness', {}, { ...VIEW, lighting: false, brightness: 0 }).text, 'Off');
  // A profile key shows the profile that runs; one for a chosen profile shows
  // that one, lit while it runs.
  assert.equal(face('profile', {}, VIEW).text, 'Gaming');
  assert.equal(face('profile', { mode: 'pick', name: 'Gaming' }, VIEW).lit, true);
  assert.equal(face('profile', { mode: 'pick', name: 'Calm' }, VIEW).lit, false);
  assert.equal(face('profile', { mode: 'pick' }, VIEW).text, 'Choose one');
  assert.equal(face('cooling', {}, VIEW).text, 'Quiet');
  // A key for one cooling profile shows it, lit while it runs.
  assert.deepEqual(face('cooling', { preset: 'quiet' }, VIEW), { label: 'Cooling · on', text: 'Quiet', bar: null, lit: true, dim: false });
  assert.deepEqual(face('cooling', { preset: 'performance' }, VIEW), { label: 'Cooling', text: 'Performance', bar: null, lit: false, dim: false });
  assert.equal(face('cooling', {}, { ...VIEW, cooling: 'custom' }).text, 'Custom');
  assert.equal(face('cooling', {}, { ...VIEW, cooling: null }).text, 'No fans');
});

test('a value key shows the value with its unit, under its own label if it has one', () => {
  assert.deepEqual(face('value', { sensor: 'cpu.temp' }, VIEW), { label: 'CPU', text: '54 °C', bar: null, lit: false, dim: false });
  assert.equal(face('value', {}, VIEW).text, '54 °C', 'the CPU temperature unless set');
  assert.equal(face('value', { sensor: 'cpu.temp', label: 'Chip' }, VIEW).label, 'Chip');
  assert.deepEqual(face('value', { sensor: 'coolant' }, VIEW), { label: 'Coolant', text: '–', bar: null, lit: false, dim: true });
});

test('without Candela every key says so', () => {
  for (const kind of ['lighting', 'brightness', 'profile', 'cooling', 'value']) {
    const f = face(kind, {}, null);
    assert.equal(f.text, 'Not running');
    assert.equal(f.dim, true);
  }
  assert.deepEqual(dialFeedback('brightness', null), { title: 'Brightness', value: 'Not running', indicator: { value: 0 } });
});

test('a dial shows the brightness on the touch strip', () => {
  assert.deepEqual(dialFeedback('lighting', VIEW), { title: 'Lighting', value: '60 %', indicator: { value: 60 } });
  assert.deepEqual(dialFeedback('brightness', { ...VIEW, lighting: false, brightness: 0 }), {
    title: 'Brightness',
    value: 'Off',
    indicator: { value: 0 },
  });
});

test('the picture is plain SVG, its text escaped and fitted', () => {
  const svg = keySvg({ label: "<Kid's>", text: '<i>&"', bar: null, lit: true, dim: false });
  assert.match(svg, /^<svg xmlns="http:\/\/www.w3.org\/2000\/svg" width="144" height="144"/);
  assert.ok(svg.includes('&lt;i&gt;&amp;&quot;'));
  assert.ok(svg.includes('&lt;KID&#39;S&gt;'));
  assert.ok(!svg.includes('<i>'));
  assert.ok(!/filter|blur/.test(svg), 'no glow');
  assert.ok(svgUrl(svg).startsWith('data:image/svg+xml,%3Csvg'));
  assert.ok(!/dominant-baseline|letter-spacing/.test(svg), 'nothing a simple renderer lacks');
  // Long names shrink, then end in "…".
  assert.equal(fit('On', 128, 40, 16).size, 40);
  const long = fit('A very long profile name indeed', 128, 40, 16);
  assert.equal(long.size, 16);
  assert.ok(long.text.endsWith('…') && long.text.length < 31);
  // Names of several words go on two lines rather than shrink to nothing.
  assert.deepEqual(layout('Late night movies', 124, 40, 16), { size: 20, lines: ['Late night', 'movies'] });
  assert.deepEqual(layout('Gaming', 124, 40, 16).lines, ['Gaming']);
  const two = keySvg({ label: 'Profile', text: 'Late night movies', bar: null, lit: false, dim: false });
  assert.equal(two.match(/<text /g)?.length, 3);
});

test('only the values that value keys show are asked for', () => {
  const keys = [
    { kind: 'value', settings: { sensor: 'gpu.temp' } },
    { kind: 'value', settings: {} },
    { kind: 'value', settings: { sensor: 'gpu.temp' } },
    { kind: 'lighting', settings: { sensor: 'nope' } },
  ];
  assert.deepEqual(wantedSensors(keys), ['gpu.temp', 'cpu.temp']);
  assert.deepEqual(wantedSensors([{ kind: 'lighting', settings: {} }]), []);
});
