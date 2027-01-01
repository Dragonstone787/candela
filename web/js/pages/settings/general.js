// @ts-check
// Settings: the language and Windows notifications (General), the website's
// address, Tailscale, the pairing code, the sheet that pairs a phone and the token programs
// on this PC sign in with (Connections), and the frame rate (This PC). The master
// brightness is the sidebar's Now block's (shell/now.js), not a setting here.

import { html, nothing, signal } from '../../base/lit.js';
import { api } from '../../lib/api.js';
import { num } from '../../lib/util.js';
import { sentenceCase } from '../../lib/format.js';
import { pairingWays } from '../../lib/service.js';
import { confirmDialog } from '../../kit/dialog.js';
import { toast } from '../../kit/toast.js';
import '../../kit/input.js';
import '../../kit/number.js';
import '../../kit/button.js';
import '../../kit/display.js';
import '../../kit/qr.js';
import '../../kit/secret.js';
import '../../kit/segmented.js';
import '../../kit/select.js';
import { status } from '../../state.js';
import { copyButton, translationNote } from './parts.js';
import { codeOf, opener, row, switchRow, val } from './board.js';
import { Source } from './source.js';
import { LANGUAGES, language, languageInfo, pickLanguage } from '../../lib/i18n.js';
import { followLanguage, languageChoice } from '../../language.js';
import { effectiveText, here, setSetting, settings, stage, value } from './store.js';
import { messages } from '../../lib/i18n.js';
import { keepPageKey } from '../../lib/page-key.js';

/** The words it shows, in one place for translations. */
const t = messages('settings.general', {
  language: 'Language',
  languageText: 'The language of this website. Like the browser: the browser’s language when Candela has it, else English.',
  languageBrowser: 'Like the browser ({name})',
  languageMachine: '{name}, translated with AI',
  languageFailed: 'Couldn’t change the language: {why}',
  bind: 'Website address',
  bindText: 'IP:port. 127.0.0.1 keeps the other computers on your network out; 0.0.0.0 lets in the ones you pair.',
  fps: 'Frame rate',
  fpsHow: 'How often effects are drawn at most; no faster than the devices and open pages take them.',
  fpsSaid: 'Frame rate: {v} fps',
  pairing: 'Pairing code',
  pairingHelp: 'Other computers on your network need this code once to open Candela. They can then watch everything and control the lighting; settings, fans, screens and modules stay with this PC.',
  pairingHere: 'This browser is paired already. The pairing code shows on the PC Candela runs on.',
  pairingThere: 'Shows on the PC Candela runs on',
  pairingOnly: 'Only this PC can reach Candela.',
  pairingLocalHelp: 'To use Candela from another computer on your network, change the website address above (to 0.0.0.0 and the same port, for example) and start Candela again. That computer then needs the pairing code shown here, once.',
  tailscale: 'Tailscale',
  tailscaleHelp: 'Devices in your own Tailscale network can then reach Candela, also away from home, and encrypted. Each still needs the pairing code once. Nothing opens on your home network. Don’t share this PC in Tailscale with people who shouldn’t reach Candela.',
  tailscaleAddress: 'Tailscale address',
  tailscaleIdle: 'Not connected',
  tailscaleCovered: 'Through the website address',
  tailscaleTurnOn: 'Turn on Tailscale',
  pairingTailscaleHelp: 'To use Candela from a phone or another computer, turn on Tailscale: devices in your own Tailscale network then reach it, also away from home. For your local network, change the website address instead (to 0.0.0.0 and the same port, for example) and start Candela again. Each device then needs the pairing code, once.',
  tailscaleWaits: 'Tailscale isn’t connected on this PC. Once it is, the QR code shows here.',
  via: 'Reach this PC through',
  viaLan: 'Local network',
  viaTailscaleText: 'The other device must be in your Tailscale network too.',
  pairingLink: 'Pairing link',
  pairPhone: 'Pair a phone',
  pairOpen: 'QR code and link',
  pairOff: 'Off: only this PC can reach Candela',
  link: 'Link',
  pairingLinkText: 'Opened on the other computer or a phone, it pairs that browser and opens Candela.',
  pairingLinkPlaceholder: 'Opened on the other computer, it pairs that browser and opens Candela. Put this PC’s address on your network in place of <this PC’s address>.',
  qr: 'Point a phone’s camera at it.',
  newCode: 'New code',
  newCodeAsk: 'Make a new pairing code?',
  newCodeText: 'Browsers and tools paired with the old code will have to pair again.',
  newCodeDone: 'New pairing code made: other computers pair again with it',
  codeCopied: 'Pairing code copied',
  linkCopied: 'Pairing link copied',
  windows: 'Windows notifications',
  windowsText: 'For every alert set to notify.',
  windowsElsewhere: 'Windows only; here, alerts show on every page.',
  desktop: 'Desktop notifications',
  desktopMissing: 'No notification service here (no desktop, or notify-send missing); alerts show on every page.',
  notifyCount: { none: 'No alert notifies', one: 'One alert notifies', other: '{n} alerts notify' },
  kept: { one: 'One setting from another version of Candela is kept in the configuration file and comes back with a version that reads it.', other: '{n} settings from another version of Candela are kept in the configuration file and come back with a version that reads them.' },
  alertsCouldnt: 'Couldn’t read the alerts',
  pairingOlder: 'Pairing needs a newer version of the Candela service.',
  pairingCouldnt: 'Couldn’t read the pairing code: {why}',
  newCodeCouldnt: 'Couldn’t make a new code: {why}',
  local: 'Programs on this PC',
  localText: 'They sign in with a token only this account can read, in the file shown here. The Candela app and “candela open” do that for you; scripts send what “candela token” prints.',
  localOpen: 'No sign-in',
  localOpenHelp: 'Candela runs with --open-local-api: every program on this PC can use it without the token.',
  newToken: 'New token',
  newTokenAsk: 'Make a new token for programs on this PC?',
  newTokenText: 'Other browsers and scripts signed in with the old token must sign in again; this window stays signed in.',
  newTokenDone: 'New token made: other browsers and scripts sign in again',
  newTokenCouldnt: 'Couldn’t make a new token: {why}',
  localOlder: 'Needs a newer version of the Candela service.',
  loading: 'Loading…',
});

/**
 * The pairing code and the addresses other computers open (`GET /api/pairing`: this
 * PC's only). Where Tailscale is installed it is asked again while it shows:
 * Tailscale connects and disconnects by itself.
 */
export const pairing = new Source(() => api.get('/api/pairing'), { when: here, every: (p) => (p?.tailscale?.installed ? 5000 : 0), retry: 5000 });

/** Whether another device can reach Candela now, one way or the other. @param {any} p */
const reachable = (p) => !!(p?.reachable ?? p?.lan);

/** The way picked in the pairing sheet; '' for the first. */
const picked = signal('');

/** How programs on this PC sign in (`GET /api/local`: this PC's only): whether the local API is open, and the token's file. */
export const localApi = new Source(() => api.get('/api/local'), { when: here });

/** The alerts, for how many notify. */
export const alerts = new Source(async () => {
  const r = await api.get('/api/alerts');
  return /** @type {any[]} */ (Array.isArray(r?.alerts) ? r.alerts : []);
});

/** The language kept in the configuration couldn't be changed: the list shows it again. */
const languageTry = signal(0);

/** Saves the language, and the page loads again in it. @param {string} choice */
async function chooseLanguage(choice) {
  try {
    const saved = await api.put('/api/appearance', { language: choice });
    followLanguage(typeof saved?.language === 'string' ? saved.language : choice);
  } catch (e) {
    toast(t('languageFailed', { why: e?.message ?? String(e) }), { kind: 'error' });
    languageTry.value++;
  }
}

/** The language: kept with the appearance (GET /api/appearance), so every screen shows the same. */
export function languageRow() {
  void languageTry.value;
  const browser = languageInfo(pickLanguage('', navigator.languages ?? [navigator.language]));
  const options = [
    { value: '', label: t('languageBrowser', { name: browser.name }) },
    ...LANGUAGES.map((l) => ({ value: l.id, label: l.machine ? t('languageMachine', { name: l.name }) : l.name })),
  ];
  return row({
    id: 'language', heading: t('language'), help: t('languageText'),
    content: html`<cd-select class="grow" label=${t('language')} hide-label settle="-1" .options=${options} .value=${languageChoice()} ?disabled=${!here()}
      @change=${(/** @type {Event} */ e) => chooseLanguage(String(/** @type {any} */ (e.currentTarget).value ?? ''))}></cd-select>`,
    below: languageInfo(language()).machine ? translationNote() : null,
  });
}

/** Windows' or the desktop's notifications: how many alerts notify, and the way to them. */
export function notificationsRow() {
  const list = alerts.value;
  const n = list ? list.filter((a) => a?.enabled !== false && a?.notify !== false).length : null;
  const platform = status.value?.platform;
  const heading = platform === 'linux' ? t('desktop') : t('windows');
  const help = platform === 'windows' ? t('windowsText')
    : platform !== 'linux' ? t('windowsElsewhere')
    : status.value?.desktop_notifications === false ? t('desktopMissing') : t('windowsText');
  return row({
    id: 'notifications', heading, anywhere: true, help,
    content: opener('#/monitor/alerts', heading, n === null ? (alerts.failed.value ? t('alertsCouldnt') : t('loading')) : t('notifyCount', { n })),
  });
}

/** Settings from another version kept in the file, said above the cards; nothing without any. */
export function keptNote() {
  const kept = num(status.value?.config?.unreadable, 0);
  return kept > 0 ? html`<cd-note text=${t('kept', { n: kept })}></cd-note>` : nothing;
}

/** The website's address, blurred whatever it is: waits for its card's Apply. */
export const bindRow = () => row({
  id: 'bind', heading: t('bind'), help: t('bindText'), aside: effectiveText('bind'), secrets: [settings.value?.effective?.bind],
  content: html`<cd-input class="st-mid" private label=${t('bind')} hide-label .value=${String(value(['bind']) ?? '')} placeholder="127.0.0.1:7733" ?disabled=${!here()}
    @change=${(/** @type {Event} */ e) => stage('bind', 'bind', ['bind'], String(/** @type {any} */ (e.currentTarget).value ?? '').trim())}></cd-input>`,
});

/** How often effects are drawn. */
export const fpsRow = () => row({
  id: 'fps', heading: t('fps'), help: t('fpsHow'), aside: effectiveText('fps'),
  content: html`<cd-number label=${t('fps')} hide-label unit="fps" min="1" max="240" step="1" .value=${num(value(['fps']), 60)} ?disabled=${!here()}
    @change=${(/** @type {Event} */ e) => setSetting('fps', ['fps'], /** @type {any} */ (e.currentTarget).value, { said: (/** @type {any} */ v) => t('fpsSaid', { v }) })}></cd-number>`,
});

/** @param {Event} e */
async function newCode(e) {
  const button = /** @type {any} */ (e.currentTarget);
  const ok = await confirmDialog({ heading: t('newCodeAsk'), message: t('newCodeText'), confirm: t('newCode'), danger: false });
  if (!ok) return;
  await button.run(async () => {
    try {
      pairing.set(await api.post('/api/pairing/rotate'));
      toast(t('newCodeDone'), { kind: 'ok' });
    } catch (err) {
      toast(t('newCodeCouldnt', { why: err?.message }), { kind: 'error' });
    }
  });
}

/** Why the pairing code doesn't show; '' while it loads or once it does. */
const pairingFailed = () => {
  const why = pairing.failed.value;
  return why === 'missing' ? t('pairingOlder') : why ? t('pairingCouldnt', { why }) : '';
};

/** Reaching Candela through Tailscale: only where Tailscale is installed. */
export function tailscaleRow() {
  const ts = pairing.value?.tailscale;
  if (!here() || !ts?.installed) return nothing;
  let state;
  if (ts.address && ts.state === 'covered') state = val(t('tailscaleCovered'), { dim: true });
  else if (ts.address) state = html`<cd-secret label=${t('tailscaleAddress')} .value=${String(ts.address)}></cd-secret>`;
  else if (!ts.connected) state = val(t('tailscaleIdle'), { dim: true });
  else if (ts.error) state = val(sentenceCase(String(ts.error)), { tone: 'bad' });
  return switchRow({ id: 'tailscale', heading: t('tailscale'), help: t('tailscaleHelp'), path: ['tailscale'], content: state, after: () => pairing.refresh() });
}

/** What to do while only this PC reaches Candela. @param {any} p */
const localHelp = (p) => (p?.tailscale?.installed && !p.tailscale.on ? t('pairingTailscaleHelp') : t('pairingLocalHelp'));

/** The pairing code, and the way to the sheet with the link and its QR code. */
export function pairingRows() {
  const p = pairing.value;
  const why = pairingFailed();
  let content;
  if (!here()) content = val(t('pairingThere'), { dim: true });
  else if (!p) content = val(why || t('loading'), { tone: why ? 'bad' : '', dim: !why });
  else if (!reachable(p)) content = val(t('pairingOnly'), { dim: true });
  else {
    content = html`<cd-secret class="settings-code" label=${t('pairing')} .value=${String(p.code ?? '')}></cd-secret>${copyButton(String(p.code ?? ''), t('codeCopied'))}
      <cd-button small ghost icon-only icon="refresh" label=${t('newCode')} @click=${newCode}></cd-button>`;
  }
  return html`${row({ id: 'pairing', heading: t('pairing'), help: p && !reachable(p) ? localHelp(p) : here() ? t('pairingHelp') : t('pairingHere'), content })}
    ${row({ id: 'pairing-link', heading: t('pairPhone'), help: t('pairingLinkText'),
      content: opener('#/settings/connections/pairing-link', t('pairPhone'), !here() ? t('pairingThere') : p && !reachable(p) ? t('pairOff') : t('pairOpen')) })}`;
}

/** @param {Event} e */
async function newToken(e) {
  const button = /** @type {any} */ (e.currentTarget);
  const ok = await confirmDialog({ heading: t('newTokenAsk'), message: t('newTokenText'), confirm: t('newToken'), danger: false });
  if (!ok) return;
  await button.run(async () => {
    try {
      keepPageKey((await api.post('/api/local/rotate'))?.key);
      toast(t('newTokenDone'), { kind: 'ok' });
    } catch (err) {
      toast(t('newTokenCouldnt', { why: err?.message }), { kind: 'error' });
    }
  });
}

/** Programs on this PC: the file with the token they sign in with, and a new one. The token itself is never here. */
export function localRow() {
  const l = localApi.value;
  const why = localApi.failed.value;
  let content;
  if (!here()) content = val(t('pairingThere'), { dim: true });
  else if (!l) content = val(why === 'missing' ? t('localOlder') : why || t('loading'), { tone: why && why !== 'missing' ? 'bad' : '', dim: !why || why === 'missing' });
  else if (l.open) content = val(t('localOpen'), { tone: 'warn' });
  else {
    content = html`${l.file ? codeOf(String(l.file)) : nothing}
      <cd-button small ghost icon-only icon="refresh" label=${t('newToken')} @click=${newToken}></cd-button>`;
  }
  return row({ id: 'local-token', heading: t('local'), help: l?.open ? t('localOpenHelp') : t('localText'), content });
}

/** The sheet that pairs a phone: the QR code, the code and the link. All in plain sight: it is opened to use them. */
export function pairingSheet() {
  const p = pairing.value;
  if (!here()) return html`<p class="settings-muted">${t('pairingHere')}</p>`;
  if (!p) return html`<p class="settings-muted" role="status">${pairingFailed() || t('loading')}</p>`;
  const ts = p.tailscale;
  if (!reachable(p)) {
    return html`<cd-note text=${t('pairingOnly')}></cd-note>
      <p class="settings-muted">${!ts?.on || !ts.installed ? localHelp(p) : ts.connected ? sentenceCase(String(ts.error ?? '')) : t('tailscaleWaits')}</p>
      ${ts?.installed && !ts.on ? html`<cd-button href="#/settings/connections/tailscale" label=${t('tailscaleTurnOn')}></cd-button>` : nothing}`;
  }
  const ways = pairingWays(p, location.host);
  const link = ways.find((w) => w.via === picked.value) ?? ways[0];
  return html`${ways.length > 1 ? html`<cd-segmented label=${t('via')} .options=${ways.map((w) => ({ value: w.via, label: w.via === 'tailscale' ? t('tailscale') : t('viaLan') }))} .value=${link.via}
      @change=${(/** @type {Event} */ e) => { picked.value = String(/** @type {any} */ (e.currentTarget).value); }}></cd-segmented>` : nothing}
    ${link.via === 'tailscale' ? html`<p class="settings-muted">${t('viaTailscaleText')}</p>` : nothing}
    ${link.placeholder ? html`<p class="settings-muted">${t('pairingLinkPlaceholder')}</p>`
    : html`<cd-qr size="m" label=${t('pairingLink')} .value=${link.url} caption=${t('qr')}></cd-qr>`}
    <dl class="settings-kv">
      <dt>${t('pairing')}</dt><dd class="settings-line"><code class="settings-code">${p.code}</code>${copyButton(String(p.code ?? ''), t('codeCopied'))}</dd>
      <dt>${t('link')}</dt><dd class="settings-line"><code class="settings-code">${link.url}</code>${copyButton(link.url, t('linkCopied'))}</dd>
    </dl>`;
}
