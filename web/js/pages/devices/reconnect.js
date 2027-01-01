// @ts-check
// Reconnect (`POST /api/devices/{id}/reconnect`): Candela closes a device and opens it
// afresh, as a restart of Candela would. The device page's menu, the list's right
// click and the error note's button all call this. A fan controller that runs is
// asked about first: its fans follow the device's own control for that moment.

import { messages } from '../../lib/i18n.js';
import { api, loadDevices, LONG_TIMEOUT, reportError, toast } from '../../core.js';
import { loadLcds } from '../../data.js';
import { confirmDialog } from '../../kit/dialog.js';
import { refreshStatus } from '../../shell.js';
import { handBackOf } from '../../lib/devices.js';

const tr = messages('devices.reconnect', {
  reconnect: 'Reconnect',
  ask: 'Reconnect {name}?',
  fans: 'Its fans follow the device’s own control for a moment, until Candela has opened it again.',
  done: '{name} reconnected',
  failed: 'Reconnecting failed',
});

/** The menus' word for it. */
export const reconnectLabel = () => tr('reconnect');

/**
 * Whether the menus offer Reconnect: on, Candela's, and not one that stopped answering
 * (opening it again at once only queues more commands it doesn't take: it needs a reset).
 * @param {any} d
 */
export function mayReconnect(d) {
  return !!d && !!d.enabled && !handBackOf(d) && !d.held && d.status?.health !== 'not_answering';
}

/** Whether Reconnect asks first: a fan controller that runs. @param {any} d */
export const reconnectAsks = (d) => Array.isArray(d?.fan_channels) && d.fan_channels.length > 0 && d.status?.state === 'running';

/**
 * Reconnects `d`, after the question where it has one; resolves whether it was done.
 * @param {any} d
 * @returns {Promise<boolean>}
 */
export async function reconnect(d) {
  if (reconnectAsks(d) && !(await confirmDialog({ heading: tr('ask', { name: d.name }), message: tr('fans'), confirm: tr('reconnect'), danger: false }))) return false;
  try {
    await api.post(`/api/devices/${encodeURIComponent(d.id)}/reconnect`, undefined, { timeout: LONG_TIMEOUT });
    await Promise.all([loadDevices(true), loadLcds(true)]);
    refreshStatus();
    toast(tr('done', { name: d.name }), { kind: 'ok' });
    return true;
  } catch (e) {
    reportError(e, tr('failed'));
    return false;
  }
}
