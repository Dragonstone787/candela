// @ts-check
// Quick control and Home Assistant (no DOM): the values to show and how to pick
// them, the Home Assistant link's state in words, and what changed in its settings.
// The contracts are `GET /api/quick/sensors`, `GET /api/tray` and `GET /api/mqtt`.

import { isObj } from './util.js';
import { sensorHardware } from './format.js';
import { messages } from './i18n.js';
import { partName, sensorNameOf, valueName } from './reading-names.js';

const t = messages('settings.link', {
  'host.plain': 'Only the broker’s name or address, without mqtt:// in front.',
  'host.like': 'Only the broker’s name or address, like 192.168.1.10 or homeassistant.local.',
  'host.port': 'The port goes in its own field.',
  connected: 'Connected',
  connecting: 'Connecting',
  connectingNow: 'Connecting…',
  notConnected: 'Not connected',
  again: 'Trying again in {s} s.',
  off: 'Off',
  enterAddress: 'Enter the broker’s address to connect.',
  notSeen: 'Home Assistant doesn’t see this PC.',
});

/* ─── Values to show ─── */

/**
 * @typedef {{ name: string, label: string, group?: string, unit?: string, text?: string, description?: string }} Choice
 */

/**
 * The choices of `GET /api/quick/sensors` in their groups, in order: Common first,
 * then each hardware's sensors.
 * @param {Choice[]} choices
 * @returns {[string, Choice[]][]}
 */
export function choiceGroups(choices) {
  const list = (Array.isArray(choices) ? choices : []).filter((c) => isObj(c) && typeof c.name === 'string');
  const names = groupNames(list);
  /** @type {Map<string, Choice[]>} */
  const groups = new Map();
  for (const c of list) {
    const g = names.get(c.name) || 'Other';
    if (!groups.has(g)) groups.set(g, []);
    groups.get(g)?.push(c);
  }
  return [...groups.entries()];
}

/**
 * Each choice's group as people read it: two cards of one model are numbered
 * ("NVIDIA GeForce RTX 3090 #1"), as on the Monitor page (`sensorHardware`).
 * @param {Choice[]} list
 * @returns {Map<string, string>}  By choice name.
 */
function groupNames(list) {
  const groupOf = (/** @type {Choice} */ c) => (typeof c.group === 'string' && c.group ? c.group : 'Other');
  const hw = sensorHardware(list.map((c) => ({ hardware: groupOf(c), id: groupOf(c) === 'Common' ? '' : c.name, label: c.label, unit: c.unit })));
  return new Map(list.map((c, i) => [c.name, groupOf(c) === 'Common' ? 'Common' : hw[i].name]));
}

/** Names of values Candela knows without a sensor list (shown before it loads). */
const KNOWN = {
  'cpu.temp': 'CPU temperature',
  'gpu.temp': 'GPU temperature',
  coolant: 'Coolant temperature',
  'cpu.load': 'CPU load',
  'gpu.load': 'GPU load',
};

/**
 * A value's name for people: from the choices ("CPU", "Tctl"), else a known name,
 * else the signal's own name.
 * @param {Choice[]} choices
 * @param {string} name
 */
export function choiceLabel(choices, name) {
  const list = Array.isArray(choices) ? choices.filter((x) => isObj(x) && typeof x.name === 'string') : [];
  const c = list.find((x) => x.name === name);
  if (c?.label && c.group && c.group !== 'Common') return `${sensorNameOf(name, c.label)} (${partName(groupNames(list).get(name) || c.group)})`;
  return valueName(KNOWN[name] || c?.label || name);
}

/**
 * `list` with `name` added at the end, once, and at most `max` long.
 * @param {string[]} list
 * @param {string} name
 * @param {number} max
 */
export function withName(list, name, max) {
  const out = (Array.isArray(list) ? list : []).filter((n) => n !== name);
  if (name) out.push(name);
  return out.slice(0, max);
}

/* ─── Home Assistant ─── */

/**
 * What the service would refuse about a broker address, or null.
 * @param {string} host
 */
export function brokerProblem(host) {
  const at = String(host || '').trim();
  if (!at) return null;
  if (/^[a-z]+:\/\//i.test(at)) return t('host.plain');
  if (/[\s/?#@]/.test(at)) return t('host.like');
  if (/:\d+$/.test(at) && !at.includes('::') && (at.match(/:/g) || []).length === 1) return t('host.port');
  return null;
}

/**
 * The Home Assistant link's state in words, without the broker's address (an error
 * from the service may still name it).
 * @param {any} status  `status` of `GET /api/mqtt`.
 * @param {{ enabled?: boolean }} settings
 * @returns {{ badge: string, kind: '' | 'ok' | 'warn' | 'bad', text: string }}
 */
export function linkStatusText(status, settings) {
  const s = isObj(status) ? status : {};
  switch (s.state) {
    case 'connected':
      return { badge: t('connected'), kind: 'ok', text: t('connected') };
    case 'connecting':
      return { badge: t('connecting'), kind: 'warn', text: t('connectingNow') };
    case 'error': {
      const err = String(s.error || t('notConnected')).replace(/\.$/, '');
      const again = typeof s.retry_s === 'number' ? ` ${t('again', { s: s.retry_s })}` : '';
      return { badge: t('notConnected'), kind: 'bad', text: `${err.charAt(0).toUpperCase()}${err.slice(1)}.${again}` };
    }
    default:
      return settings.enabled
        ? { badge: t('off'), kind: '', text: t('enterAddress') }
        : { badge: t('off'), kind: '', text: t('notSeen') };
  }
}

/** The settings `PUT /api/mqtt` takes (the rest of `GET /api/mqtt` is for showing). */
const MQTT_FIELDS = ['enabled', 'host', 'port', 'username', 'tls', 'ca_file', 'discovery_prefix', 'node_id', 'name', 'control', 'sensors', 'interval_s'];

/**
 * The change to send: the settings that differ from the saved ones, and the
 * password only when one was typed (`password`) or removed (`password: ""`).
 * @param {Record<string, any>} saved  `GET /api/mqtt`.
 * @param {Record<string, any>} draft  The same, edited; `password` when typed.
 * @returns {Record<string, any>}
 */
export function mqttPatch(saved, draft) {
  /** @type {Record<string, any>} */
  const out = {};
  for (const k of MQTT_FIELDS) {
    if (!(k in draft)) continue;
    if (JSON.stringify(draft[k]) !== JSON.stringify(saved[k])) out[k] = draft[k];
  }
  if (typeof draft.password === 'string') out.password = draft.password;
  return out;
}
