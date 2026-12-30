// The settings of a Candela key. Stream Deck opens this page and calls
// connectElgatoStreamDeckSocket. The page talks only to Stream Deck, and through
// it to the plugin, which asks Candela for the profiles and values to choose
// from. It never calls Candela itself: Candela refuses web pages.
'use strict';

(() => {
  const KINDS = {
    'com.candela.lighting': 'lighting',
    'com.candela.brightness': 'brightness',
    'com.candela.profile': 'profile',
    'com.candela.cooling': 'cooling',
    'com.candela.value': 'value',
  };
  /** What a key does before its settings are changed (as the plugin reads them). */
  const DEFAULTS = {
    lighting: { mode: 'toggle' },
    brightness: { mode: 'up', value: 50 },
    profile: { mode: 'next', name: '' },
    cooling: { preset: '' },
    value: { sensor: 'cpu.temp', label: '' },
  };
  /** Names of the common values, shown while Candela can't be asked. */
  const NAMES = { 'cpu.temp': 'CPU temperature', 'gpu.temp': 'GPU temperature', coolant: 'Coolant', 'cpu.load': 'CPU load', 'gpu.load': 'GPU load' };
  const SHORT = { 'cpu.temp': 'CPU', 'gpu.temp': 'GPU', coolant: 'Coolant', 'cpu.load': 'CPU load', 'gpu.load': 'GPU load' };
  /** Candela's cooling profiles, shown while Candela can't be asked. */
  const COOLING = [
    { id: 'quiet', name: 'Quiet' },
    { id: 'balanced', name: 'Balanced' },
    { id: 'performance', name: 'Performance' },
  ];

  let socket = null;
  let uuid = '';
  let action = '';
  let kind = '';
  /** @type {Record<string, any>} */
  let settings = {};
  /** The plugin's answer: profiles, cooling profiles, values, whether Candela was found. */
  let choices = null;
  let askTimer = 0;
  let labelTimer = 0;

  const $ = (id) => document.getElementById(id);
  const send = (msg) => socket && socket.readyState === 1 && socket.send(JSON.stringify(msg));
  const toPlugin = (payload) => send({ event: 'sendToPlugin', action, context: uuid, payload });
  const value = (key) => (settings[key] ?? DEFAULTS[kind]?.[key] ?? '');

  window.connectElgatoStreamDeckSocket = (port, piUuid, registerEvent, _info, actionInfo) => {
    uuid = piUuid;
    const info = JSON.parse(actionInfo);
    action = info.action;
    kind = KINDS[action] || '';
    settings = info.payload?.settings || {};
    socket = new WebSocket(`ws://127.0.0.1:${port}`);
    socket.onopen = () => {
      send({ event: registerEvent, uuid });
      ask(3);
    };
    socket.onmessage = (ev) => {
      let msg;
      try {
        msg = JSON.parse(ev.data);
      } catch {
        return;
      }
      if (msg.event === 'sendToPropertyInspector' && msg.payload?.choices) {
        clearTimeout(askTimer);
        choices = msg.payload.choices;
        show();
      } else if (msg.event === 'didReceiveSettings') {
        settings = msg.payload?.settings || {};
        show();
      }
    };
    wire();
    show();
  };

  /** Asks the plugin for the choices; again after a while if it doesn't answer. */
  function ask(tries) {
    toPlugin({ ask: 'choices' });
    clearTimeout(askTimer);
    if (tries > 1) askTimer = setTimeout(() => ask(tries - 1), 1500);
  }

  function save() {
    send({ event: 'setSettings', context: uuid, payload: settings });
  }

  function wire() {
    for (const el of document.querySelectorAll('[data-key]')) {
      const key = el.dataset.key;
      const read = () => (el.dataset.number !== undefined ? Number(el.value) : el.value);
      if (el.type === 'range') {
        el.addEventListener('input', () => {
          $('brightness-shown').textContent = `${el.value} %`;
        });
      }
      if (el.type === 'text') {
        el.addEventListener('input', () => {
          clearTimeout(labelTimer);
          labelTimer = setTimeout(() => {
            settings[key] = read().trim();
            save();
          }, 400);
        });
        continue;
      }
      el.addEventListener('change', () => {
        settings[key] = read();
        save();
        show();
      });
    }
    const address = $('address');
    const setAddress = () => toPlugin({ address: address.value.trim() });
    $('address-save').addEventListener('click', setAddress);
    address.addEventListener('keydown', (ev) => {
      if (ev.key === 'Enter') {
        ev.preventDefault();
        setAddress();
      }
    });
  }

  /** Shows the rows of this kind of key, with its settings and the choices. */
  function show() {
    $('form').hidden = !kind;
    // "This profile" chosen before the profiles were known: the first one.
    if (kind === 'profile' && value('mode') === 'pick' && !settings.name && choices?.profiles?.length) {
      settings.name = choices.profiles[0];
      save();
    }
    for (const el of document.querySelectorAll('[data-for]')) {
      const kinds = el.dataset.for.split(' ');
      const [k, v] = (el.dataset.when || '=').split('=');
      el.hidden = !kinds.includes(kind) || (k !== '' && String(value(k)) !== v);
    }
    fillProfiles($('profile-name'));
    fillCooling($('cooling-preset'));
    fillSensors($('value-sensor'));
    for (const el of document.querySelectorAll('[data-key]')) {
      if (el.closest('[hidden]') || document.activeElement === el) continue;
      el.value = String(value(el.dataset.key));
    }
    $('brightness-shown').textContent = `${value('value')} %`;
    showConnection();
  }

  function option(val, text, disabled = false) {
    const o = document.createElement('option');
    o.value = val;
    o.textContent = text;
    o.disabled = disabled;
    return o;
  }

  function fillProfiles(sel) {
    const names = choices?.profiles || [];
    const now = String(value('name'));
    const opts = names.map((n) => option(n, n));
    if (now && !names.includes(now)) opts.unshift(option(now, choices ? `${now} (not found)` : now));
    if (!opts.length) opts.push(option('', choices?.found ? 'No profiles yet' : 'Candela isn’t running', true));
    sel.replaceChildren(...opts);
  }

  function fillCooling(sel) {
    const list = choices?.cooling?.length ? choices.cooling : COOLING;
    sel.replaceChildren(option('', 'Next cooling profile'), ...list.map((c) => option(c.id, c.name)));
  }

  function fillSensors(sel) {
    const list = choices?.sensors || [];
    const now = String(value('sensor'));
    const groups = new Map();
    for (const s of list) {
      if (!groups.has(s.group)) groups.set(s.group, []);
      const text = s.description || s.label;
      groups.get(s.group).push(option(s.name, s.text && s.text !== '–' ? `${text} · ${s.text}` : text));
    }
    const kids = [];
    const known = list.find((s) => s.name === now);
    if (!known) {
      const name = NAMES[now] || now;
      kids.push(option(now, choices?.found ? `${name} (no value now)` : name));
    }
    // The label the key shows unless another is typed.
    $('value-label').placeholder = known?.label || SHORT[now] || now;
    for (const [name, opts] of groups) {
      const g = document.createElement('optgroup');
      g.label = name;
      g.append(...opts);
      kids.push(g);
    }
    sel.replaceChildren(...kids);
  }

  function showConnection() {
    const dot = $('status-dot');
    const details = $('connection');
    const address = $('address');
    if (!choices) {
      dot.className = 'dot';
      $('status').textContent = 'Looking for Candela…';
      return;
    }
    if (document.activeElement !== address) address.value = choices.address || '';
    const err = $('address-error');
    err.textContent = choices.error || '';
    err.hidden = !choices.error;
    if (choices.found) {
      dot.className = 'dot good';
      $('status').textContent = choices.how === 'address' ? `Candela at ${choices.address}` : 'Candela found on this PC';
      if (!choices.error) details.open = false;
    } else {
      dot.className = 'dot warn';
      $('status').textContent = choices.problem || 'Candela isn’t running';
      details.open = true;
    }
  }
})();
