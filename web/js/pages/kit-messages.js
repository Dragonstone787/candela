// @ts-check
// The kit page's app messages (kit.js shows them in each theme): banners in
// each tone, the safety banner on top of everything, the status chips, the
// progress of a job, private text, and the QR code that pairs a phone.

import { html } from '../base/lit.js';
import { toast } from '../kit/index.js';

/** The overview's status chips: the alert comes first, wherever it stands. */
const CHIPS = [
  { key: 'cpu', icon: 's-temperature', label: 'CPU', value: '54 °C', href: '#/monitor' },
  { key: 'gpu', icon: 's-temperature', label: 'GPU', value: '61 °C', href: '#/monitor' },
  { key: 'alert', icon: 'warn', label: 'Coolant', value: '41 °C', tone: 'bad', href: '#/monitor/alerts' },
  { key: 'cooling', icon: 'fan', label: 'Cooling', value: 'Balanced', href: '#/cooling' },
  { key: 'pump', icon: 'pump', label: 'Pump', value: '2 400 rpm', tone: 'warn', href: '#/cooling' },
  { key: 'lighting', icon: 'lighting', label: 'Lighting', value: 'Aurora', run: () => toast('Lighting chip pressed', { kind: 'ok' }) },
  { key: 'game', icon: 'games', label: 'Playing', value: 'game.exe' },
];

/** An install's steps: under way, and one that failed. */
const RUNNING = [
  { key: 'downloading', label: 'Download', state: 'done' },
  { key: 'checking', label: 'Check', state: 'done' },
  { key: 'prompt', label: 'Windows asks', state: 'now', detail: 'Allow it in the window Windows shows' },
  { key: 'installing', label: 'Install', state: 'next' },
];
const FAILED = [
  { key: 'downloading', label: 'Download', state: 'done' },
  { key: 'checking', label: 'Check', state: 'failed', detail: 'The installer’s signature doesn’t match; nothing was installed.' },
  { key: 'installing', label: 'Install', state: 'next' },
];

/** A pairing link as Settings shows it: this PC's address on the network and the code. */
const PAIRING = 'http://192.168.1.20:7777/pair?code=7KQM-4XRT-9WPC-H2NB-6DFA';

const HOT = 'Overheating: the coolant is at 62 °C.';
const HOT_TEXT = html`Every fan and pump Candela controls runs at full speed until it cools down. <a href="#/cooling">Cooling</a>`;

/**
 * Shows the safety banner over the page (and over any dialog), or takes it away.
 * It goes when the kit page does.
 * @param {Event} e
 */
function toggleSafety(e) {
  const there = document.querySelector('body > cd-banner[tone="safety"]');
  if (there) {
    there.remove();
    return;
  }
  const b = /** @type {import('../kit/banner.js').CdBanner} */ (document.createElement('cd-banner'));
  Object.assign(b, { tone: 'safety', heading: HOT, text: HOT_TEXT, dismissible: true });
  b.addEventListener('close', () => b.remove());
  document.body.append(b);
  const page = /** @type {HTMLElement} */ (e.target).closest('cd-kit-page');
  /** @type {any} */ (page)?.life?.addEventListener('abort', () => b.remove());
}

export function messageCards() {
  return html`<cd-card heading="Banners">
      <cd-banner heading="Update ready" text="Candela 0.1.19 is downloaded; it installs when Candela restarts." dismissible
        .actions=${html`<cd-button small primary label="Restart now"></cd-button>`}></cd-banner>
      <cd-banner tone="ok" heading="Paired." text="This browser can change settings now."></cd-banner>
      <cd-banner tone="warn" heading="Settings can’t be saved." text="The disk is full; changes last until Candela stops."
        .actions=${html`<cd-button small label="Try again"></cd-button>`}></cd-banner>
      <cd-banner tone="bad" heading="Candela isn’t answering." text="The page shows the values it had last." dismissible
        .actions=${html`<cd-button small label="Reconnect"></cd-button>`}></cd-banner>
      <cd-banner tone="safety" inline heading=${HOT} .text=${HOT_TEXT}></cd-banner>
      <cd-toolbar><cd-button label="Show the safety banner" @click=${toggleSafety}></cd-button></cd-toolbar>
    </cd-card>
    <cd-card heading="Status chips">
      <cd-status-chips label="Status" .chips=${CHIPS}></cd-status-chips>
    </cd-card>
    <cd-card heading="Jobs">
      <cd-progress label="Download" value="0.42" detail="12 of 29 MB"></cd-progress>
      <cd-progress label="Installing PawnIO"></cd-progress>
      <cd-progress label="Update" value="1" tone="ok" detail="Installed; Candela restarts by itself."></cd-progress>
      <cd-progress label="Download" value="0.7" tone="bad" detail="The connection dropped at 70 %."></cd-progress>
      <cd-steps label="Install steps" .steps=${RUNNING}></cd-steps>
      <cd-steps label="Install steps, failed" .steps=${FAILED}></cd-steps>
    </cd-card>
    <cd-card heading="Private text">
      <p><cd-secret label="Pairing code" .value=${'482913'}></cd-secret></p>
      <p><cd-secret parts .value=${'Couldn’t reach 192.168.1.20:1883; see C:\\Users\\joe\\candela.log.'}></cd-secret></p>
      <cd-note tone="bad" text="No answer from 192.168.1.20: a note, a toast and a banner blur it by themselves."></cd-note>
    </cd-card>
    <cd-card heading="Pairing">
      <cd-grid min="160px">
        <cd-qr label="Pairing link" value=${PAIRING} caption="Point the phone’s camera at it to open Candela there."></cd-qr>
        <cd-qr label="Pairing link" size="s" level="H" value=${PAIRING} caption="Small, and more of it may be lost: level H."></cd-qr>
        <cd-qr label="Pairing link" caption="Blank while the link loads."></cd-qr>
        <cd-qr label="Too much" size="s" value=${'x'.repeat(3000)} caption="Too long a text."></cd-qr>
      </cd-grid>
    </cd-card>`;
}
