// The Cooler card of a device's LED layout tab, for a COMMANDER CORE with a
// cooler on its pump port: the ring check while the controller hasn't measured
// the pump head's ring, and which ELITE LCD cap is the pump head's screen. The
// words and the check's colours are in lib/cooler.js.

import { enc } from '../../lib/util.js';
import { pairingText, RING_CHECK_MS, RING_OPTION, ringCheck, ringCheckText, screenOptions, screenValue } from '../../lib/cooler.js';
import { api, btn, busy, h, reportError, store, toast } from '../../core.js';
import { note, selectInput } from '../../ui.js';
import { onThisPc, thisPcOnly } from '../../shell.js';
import { highlight } from '../../drawings.js';
import { optionText } from '../../lib/device-words.js';
import { messages } from '../../lib/i18n.js';

const t = messages('devices.cooler', {
  cooler: 'Cooler',
  check: 'Check the ring size',
  newer: 'The check needs a newer Candela service.',
  lightFailed: 'Couldn\'t light the cooler',
  checkTitle: 'Light the ring red and each fan port in a colour of its own for a few seconds; nothing is saved on the cooler',
  needsOn: 'The check lights the real cooler, so it needs the device on.',
  notLit: 'The ring isn’t lit now, so there is nothing to check.',
  noRing: 'The controller didn’t report the pump head’s ring. ',
  usesDefault: 'Candela uses “{value}” for it, from the pump head’s version (or, when that is unknown, whether an LCD cap is connected). The check shows whether that is right; if not, change Pump head ring under Setup.',
  usesSet: 'Candela uses “{value}” for it, as set under Setup (Pump head ring). The check shows whether that is right.',
  capLabel: 'The LCD cap of this cooler',
  pairsAgain: 'Candela pairs the screen again',
  noScreen: 'This cooler has no screen',
  picked: 'Screen picked',
  pickFailed: 'Couldn\'t pick the screen',
  screen: 'Screen',
  onlyHere: 'Only on the PC Candela runs on.',
});

/**
 * The card, or null for a device with neither an unmeasured ring nor a screen
 * to pair.
 * @param {any} d the device
 * @param {AbortSignal} signal
 * @param {() => void} onChanged after its screen was picked
 */
export function coolerCard(d, signal, onChanged) {
  const ring = (Array.isArray(d?.options) ? d.options : []).find((o) => o?.key === RING_OPTION) || null;
  const pairing = d?.screen_pairing && typeof d.screen_pairing === 'object' ? d.screen_pairing : null;
  if (!ring && !pairing) return null;
  const card = h('section', { class: 'card pad', dataset: { part: 'cooler' } }, h('h3', { class: 'side-h' }, t('cooler')));
  if (ring) card.append(ringPart(d, ring, signal));
  if (pairing) card.append(screenPart(d, pairing, onChanged));
  return card;
}

/** The ring's size, as Candela guesses it, and the check. @param {any} d @param {any} ring @param {AbortSignal} signal */
function ringPart(d, ring, signal) {
  const check = ringCheck(d.zones);
  const status = h('p', { class: 'help', role: 'status' });
  let litUntil = 0;
  const checkBtn = btn(t('check'), async () => {
    if (!check) return;
    await busy(checkBtn, async () => {
      try {
        await highlight(d.id, check);
        litUntil = Date.now() + RING_CHECK_MS;
        status.textContent = ringCheckText(d.zones);
      } catch (e) {
        if (e.missing) status.textContent = t('newer');
        else reportError(e, t('lightFailed'));
      }
    });
  }, { sm: true, icon: 'identify', title: t('checkTitle') });
  checkBtn.dataset.role = 'ring-check';
  // Leaving the page ends a check still lit.
  signal.addEventListener('abort', () => {
    if (Date.now() < litUntil) highlight(d.id, { ranges: [], ms: 0 }).catch(() => {});
  });
  const why = !d.enabled ? t('needsOn')
    : !check ? t('notLit')
      : store.features.highlight === false ? t('newer') : '';
  if (why) { checkBtn.disabled = true; status.textContent = why; }
  return h('div', { class: 'cooler-ring' },
    note([
      h('strong', {}, t('noRing')),
      h('span', {}, ring.value === ring.default
        ? t('usesDefault', { value: optionText(ring.value) })
        : t('usesSet', { value: optionText(ring.value) })),
    ], 'info'),
    h('div', { class: 'inline' }, thisPcOnly(checkBtn)),
    status);
}

/** Which LCD cap is the pump head's screen. @param {any} d @param {any} pairing @param {() => void} onChanged */
function screenPart(d, pairing, onChanged) {
  const text = h('p', { class: 'help', dataset: { role: 'screen-text' } }, pairingText(pairing));
  const pick = selectInput({
    options: screenOptions(pairing),
    value: screenValue(pairing),
    label: t('capLabel'),
    cls: 'sm',
    onChange: async (v) => {
      try {
        const fresh = await api.put(`/api/devices/${enc(d.id)}/screen`, { screen: v });
        if (fresh && typeof fresh === 'object' && 'screen_pairing' in fresh) d.screen_pairing = fresh.screen_pairing;
        text.textContent = pairingText(d.screen_pairing);
        toast(v === 'auto' ? t('pairsAgain') : v === 'none' ? t('noScreen') : t('picked'), { kind: 'ok', timeout: 1800 });
        onChanged();
      } catch (e) {
        reportError(e, t('pickFailed'));
        pick.value = screenValue(d.screen_pairing);
      }
    },
  });
  pick.dataset.role = 'screen-pick';
  return h('div', { class: 'cooler-screen' },
    h('label', { class: 'field' }, h('span', {}, t('screen')), thisPcOnly(pick)),
    text,
    onThisPc() ? null : h('p', { class: 'help' }, t('onlyHere')));
}
