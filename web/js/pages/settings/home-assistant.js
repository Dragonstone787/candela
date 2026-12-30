// @ts-check
// Settings › Connections › Home Assistant: the PC in Home Assistant over MQTT
// (`GET`/`PUT /api/mqtt`, this PC only): the broker and its login, what Home
// Assistant may change, the sensors it gets (chosen in a side sheet, which also
// says what it has now), and the link's state. Turning sharing on or off counts at
// once; the other changes wait for the card's Apply, which connects to the broker
// again with them. What waits stays while the website runs, also on another page.

import { html, nothing, signal } from '../../base/lit.js';
import { api, apiMaybe } from '../../lib/api.js';
import { clone, isObj } from '../../lib/util.js';
import { brokerProblem, choiceLabel, linkStatusText, mqttPatch } from '../../lib/quick.js';
import { guardUnsaved } from '../../core.js';
import '../../kit/input.js';
import '../../kit/number.js';
import '../../kit/switch.js';
import '../../kit/button.js';
import '../../kit/display.js';
import { headApply, opener, row, val } from './board.js';
import { Source } from './source.js';
import { t as words, here, save } from './store.js';
import { valuePicker } from './values.js';
import { messages } from '../../lib/i18n.js';

const t = messages('settings.home-assistant', {
  ha: 'Home Assistant',
  share: 'Share this PC',
  shareText: 'Home Assistant finds this PC by itself (MQTT discovery): a light for the lighting, the profile and the cooling profile to choose from, and the sensors. They show as unavailable while the PC is off.',
  shareOn: 'Saved; Candela connects to the broker',
  shareOff: 'Home Assistant no longer sees this PC',
  far: 'Set up on the PC Candela runs on',
  broker: 'Broker',
  brokerAddress: 'Broker address',
  brokerPort: 'Broker port',
  brokerHelp: 'The MQTT broker Home Assistant uses. With Home Assistant OS, that is the Mosquitto broker add-on on the Home Assistant machine, port 1883.',
  login: 'Login',
  loginHelp: 'A Home Assistant user works with the Mosquitto add-on. The password stays in Candela’s settings file, which only your own account can read.',
  user: 'User name',
  password: 'Password',
  passwordSaved: 'Password saved',
  passwordRemoved: 'Removed when you apply',
  remove: 'Remove',
  tls: 'Encryption',
  tlsSwitch: 'Encrypt the connection (TLS)',
  tlsHelp: 'TLS, for a broker set up for it (port 8883 as a rule). A broker with a certificate of its own making needs its certificate authority’s file (PEM).',
  ca: 'Certificate authority file',
  caPlaceholder: 'Certificate file (optional)',
  may: 'Remote control',
  mayHelp: 'What’s off isn’t shared at all. Sensors are always shared, so Home Assistant can get sensors only.',
  lighting: 'Lighting',
  cooling: 'Cooling',
  mayLighting: 'Turn the lighting on and off, dim it and choose the profile',
  mayCooling: 'Choose the cooling profile',
  sensors: 'Shared sensors',
  sensorsNone: 'None',
  defaults: 'Default values',
  interval: 'Sensor updates',
  intervalText: 'Values go out only when they change, and at most this often. Lighting and profile changes go out at once.',
  name: 'Name in Home Assistant',
  nameText: 'The device’s name in Home Assistant.',
  node: 'Device id',
  nodeText: 'In the MQTT topics (candela/<id>/…) and Home Assistant’s ids. Changing it makes new entities.',
  prefix: 'Discovery prefix',
  prefixText: 'Home Assistant’s MQTT discovery prefix: homeassistant unless you changed it there.',
  shared: 'Shared now',
  last: 'Last from Home Assistant: {c}',
  nothing: 'Nothing',
  nothingYet: 'Nothing while it isn’t connected',
  restarts: 'Connects to the broker again',
  applied: 'Home Assistant settings applied',
  appliedOn: 'Home Assistant settings applied; Candela connects to the broker again',
  unsaved: 'Home Assistant settings waiting for Apply',
  couldnt: 'Couldn’t read the Home Assistant settings: {why}',
  loading: 'Loading…',
  sensorsWhat: 'sensors Home Assistant gets',
  thisPc: 'This PC’s name',
});

/** Most sensors Home Assistant gets (the service's limit). */
const MAX_SENSORS = 32;

/** The rows and the settings each shows, for their Apply. */
const ROWS = /** @type {Record<string, string[]>} */ ({
  'mqtt-broker': ['host', 'port'],
  'mqtt-login': ['username', 'password'],
  'mqtt-tls': ['tls', 'ca_file'],
  'mqtt-control': ['control'],
  'mqtt-sensors': ['sensors'],
  'mqtt-interval': ['interval_s'],
  'mqtt-names': ['name'],
  'mqtt-node': ['node_id'],
  'mqtt-prefix': ['discovery_prefix'],
});

/**
 * What the service has (GET /api/mqtt) and the edits waiting for Apply, kept
 * while the website runs so another page doesn't lose them.
 */
const state = {
  /** @type {any} */
  saved: null,
  /** The settings being edited; `password` only once one is typed. @type {any} */
  draft: null,
};
/** Bumped when the draft changes, so the rows draw again. */
const edits = signal(0);
/** Apply is on its way. */
const applying = signal(false);

/** What's wrong with the broker's address: the page's check, or the service's. */
const hostError = signal('');

/** The settings that differ from the service's. */
const changes = () => (state.saved && state.draft ? mqttPatch(state.saved, state.draft) : {});

guardUnsaved((to) => (to === null && Object.keys(changes()).length ? t('unsaved') : null));

/** The settings in an answer, without the link's state. @param {any} v */
const settingsOf = (v) => { const { status: _s, ...rest } = v || {}; return rest; };

/** The settings and the link's state, every 3 s while they show. Edits waiting stay; without any, the rows follow the service. */
export const mqtt = new Source(() => api.get('/api/mqtt'), {
  when: here,
  every: () => 3000,
  retry: 3000,
  seen: (v) => {
    const waiting = Object.keys(changes()).length > 0;
    state.saved = v;
    if (!state.draft || !waiting) state.draft = clone(v);
    edits.value++;
  },
});

/** The values there are to share. */
export const sensorChoices = new Source(async () => {
  const c = await apiMaybe('/api/quick/sensors');
  return /** @type {any[]} */ (Array.isArray(c?.sensors) ? c.sensors : []);
}, { when: here });

/** Records an edit: its card shows Apply. @param {string} key @param {unknown} v */
function edit(key, v) {
  if (!state.draft) return;
  state.draft = { ...state.draft, [key]: v };
  edits.value++;
}

/** Whether a row's settings differ from the service's. @param {string} id */
const waits = (id) => { const all = Object.keys(changes()); return (ROWS[id] ?? []).some((k) => all.includes(k)); };

function revert() {
  state.draft = clone(state.saved);
  hostError.value = '';
  edits.value++;
}

/**
 * Sends what waits (and `extra`); the rows say how it went.
 * @param {Record<string, unknown>} [extra]  Sharing on or off, which counts at once.
 * @param {string} [said]
 */
async function applyChanges(extra = {}, said = '') {
  const patch = { ...changes(), ...extra };
  if (!Object.keys(patch).length) return;
  const problem = 'host' in patch ? brokerProblem(String(patch.host ?? '')) : null;
  if (problem) { hostError.value = problem; return; }
  const ids = Object.entries(ROWS).filter(([, keys]) => keys.some((k) => k in patch)).map(([id]) => id);
  if ('enabled' in patch) ids.push('mqtt');
  applying.value = true;
  const before = settingsOf(state.saved);
  const ok = await save(ids, async () => {
    try {
      state.saved = await api.put('/api/mqtt', patch);
        mqtt.set(state.saved);
    } catch (e) {
      // The service names the field first ("host: …"); the edits stay.
      const msg = /** @type {Error} */ (e).message;
      if (/^host/.test(msg)) hostError.value = msg.replace(/^host: /, '');
      throw e;
    }
    state.draft = clone(state.saved);
    hostError.value = '';
  }, {
    done: said || (state.saved?.enabled ? t('appliedOn') : t('applied')),
    // Undo sends the settings as they were (the password stays as it is now).
    undo: () => {
      const back = mqttPatch(state.saved, { ...before, password: undefined });
      delete back.password;
      if (Object.keys(back).length) {
        state.draft = { ...clone(state.saved), ...back };
        applyChanges({}, t('applied'));
      }
    },
  });
  applying.value = false;
  if (!ok && 'enabled' in extra && state.draft) state.draft = { ...state.draft, enabled: state.saved?.enabled };
  edits.value++;
}

/** Apply and Cancel for the card's head while something waits. */
export function haApply() {
  void edits.value;
  return Object.keys(changes()).length ? headApply(t('restarts'), applying.value, () => applyChanges(), revert) : nothing;
}

/** Home Assistant's settings, once they are there. */
function draftNow() {
  void edits.value;
  void mqtt.value;
  return isObj(state.draft) && state.saved ? state.draft : null;
}

/** Why there is nothing to set (yet). */
function whyNot() {
  const failed = mqtt.failed.value;
  return !here() ? t('far') : failed === 'missing' ? words('older', { what: t('ha') }) : failed ? t('couldnt', { why: failed }) : t('loading');
}

/** A text field of the draft. @param {any} d @param {string} key @param {string} label @param {string} [placeholder] @param {{ off?: boolean, hide?: boolean }} [o]  `hide`: blurred until a click. */
const text = (d, key, label, placeholder = '', { off = false, hide = false } = {}) => html`<cd-input class="grow" ?private=${hide} label=${label} hide-label .value=${d[key] || ''} placeholder=${placeholder} ?disabled=${off}
  @input=${(/** @type {Event} */ e) => edit(key, String(/** @type {any} */ (e.currentTarget).value ?? '').trim())}></cd-input>`;

/** @param {any} d */
const chosen = (d) => /** @type {string[]} */ (Array.isArray(d.sensors) ? d.sensors : []);

/** The Home Assistant card's rows. */
export function haRows() {
  const d = here() ? draftNow() : null;
  const failed = here() && !!mqtt.failed.value && mqtt.failed.value !== 'missing';
  if (!d) return row({ id: 'mqtt', heading: t('share'), help: t('shareText'), content: val(whyNot(), { tone: failed ? 'bad' : '', dim: !failed }) });
  const link = linkStatusText(state.saved.status, state.saved);
  const control = isObj(d.control) ? d.control : { lighting: true, cooling: false };
  const tls = !!d.tls;
  const port = d.port ?? 1883;
  const may = (/** @type {string} */ k, /** @type {string} */ label, /** @type {string} */ short) => html`<cd-switch label=${label} text=${short} .checked=${!!control[k]}
    @change=${(/** @type {Event} */ e) => edit('control', { ...control, [k]: /** @type {HTMLInputElement} */ (e.currentTarget).checked })}></cd-switch>`;
  const names = chosen(d).map((n) => choiceLabel(sensorChoices.value ?? [], n)).join(', ');
  const restarts = t('restarts');
  const own = (/** @type {string} */ id, /** @type {string} */ heading, /** @type {string} */ help, /** @type {unknown} */ content) => row({ id, heading, help, content, waits: waits(id), restarts });
  return html`
    ${row({
      id: 'mqtt', heading: t('share'), help: t('shareText'),
      content: html`<cd-switch label=${t('share')} hide-label data-role="ha-on" .checked=${!!d.enabled} ?disabled=${applying.value}
          @change=${(/** @type {Event} */ e) => {
            const on = /** @type {HTMLInputElement} */ (e.currentTarget).checked;
            // Turning it on sends what was typed with it.
            applyChanges({ enabled: on }, on ? t('shareOn') : t('shareOff'));
          }}></cd-switch>${val(link.text || link.badge, { tone: link.kind, dim: !link.kind, live: true, secrets: [state.saved.host] })}`,
    })}
    ${own('mqtt-broker', t('broker'), t('brokerHelp'), html`<cd-input class="grow" private label=${t('brokerAddress')} hide-label data-role="ha-host" .value=${d.host || ''} placeholder=${'homeassistant.local'}
        error=${hostError.value}
        @input=${(/** @type {Event} */ e) => {
          const v = String(/** @type {any} */ (e.currentTarget).value ?? '');
          hostError.value = brokerProblem(v) || '';
          edit('host', v.trim());
        }}></cd-input>
      <cd-number class="st-port" label=${t('brokerPort')} hide-label .value=${port} min="1" max="65535" step="1"
        @change=${(/** @type {Event} */ e) => edit('port', Number(/** @type {any} */ (e.currentTarget).value))}></cd-number>`)}
    ${own('mqtt-login', t('login'), t('loginHelp'), html`${text(d, 'username', t('user'), t('user'), { hide: true })}
      <cd-input class="grow" type="password" label=${t('password')} hide-label autocomplete="new-password" .value=${typeof d.password === 'string' ? d.password : ''}
        placeholder=${d.password === '' ? t('passwordRemoved') : d.password_set ? t('passwordSaved') : t('password')}
        @input=${(/** @type {Event} */ e) => edit('password', String(/** @type {any} */ (e.currentTarget).value ?? ''))}></cd-input>
      ${d.password_set && d.password !== '' ? html`<cd-button small ghost icon-only icon="x" label=${t('remove')} @click=${() => edit('password', '')}></cd-button>` : nothing}`)}
    ${own('mqtt-tls', t('tls'), t('tlsHelp'), html`<cd-switch label=${t('tlsSwitch')} hide-label .checked=${tls}
        @change=${(/** @type {Event} */ e) => {
          const on = /** @type {HTMLInputElement} */ (e.currentTarget).checked;
          // TLS brokers listen on 8883 as a rule.
          const next = on && port === 1883 ? 8883 : !on && port === 8883 ? 1883 : port;
          if (next !== port) state.draft = { ...state.draft, port: next };
          edit('tls', on);
        }}></cd-switch>${text(d, 'ca_file', t('ca'), t('caPlaceholder'), { off: !tls, hide: true })}`)}
    ${own('mqtt-control', t('may'), t('mayHelp'), html`${may('lighting', t('mayLighting'), t('lighting'))}${may('cooling', t('mayCooling'), t('cooling'))}`)}
    ${own('mqtt-sensors', t('sensors'), '', opener('#/settings/connections/mqtt-sensors', t('sensors'), names || t('sensorsNone')))}
    ${own('mqtt-interval', t('interval'), t('intervalText'), html`<cd-number label=${t('interval')} hide-label .value=${d.interval_s ?? 10} min="2" max="3600" step="1" unit="s"
      @change=${(/** @type {Event} */ e) => edit('interval_s', Number(/** @type {any} */ (e.currentTarget).value))}></cd-number>`)}
    ${own('mqtt-names', t('name'), t('nameText'), text(d, 'name', t('name'), d.default_name || t('thisPc')))}
    ${own('mqtt-node', t('node'), t('nodeText'), text(d, 'node_id', t('node')))}
    ${own('mqtt-prefix', t('prefix'), t('prefixText'), text(d, 'discovery_prefix', t('prefix'), 'homeassistant'))}`;
}

/** The sheet of the sensors: which Home Assistant gets, and what it has now. */
export function haSensorsSheet() {
  const d = here() ? draftNow() : null;
  if (!d) return html`<p class="settings-muted" role="status">${whyNot()}</p>`;
  const s = isObj(state.saved.status) ? state.saved.status : {};
  const entities = /** @type {string[]} */ (Array.isArray(s.entities) ? s.entities : []);
  const sensors = chosen(d);
  const defaults = Array.isArray(d.default_sensors) ? d.default_sensors : [];
  return html`${valuePicker({ names: sensors, choices: sensorChoices.value ?? [], max: MAX_SENSORS, what: t('sensorsWhat'), onChange: (list) => edit('sensors', list) })}
    <div class="settings-line">${JSON.stringify(sensors) !== JSON.stringify(defaults)
      ? html`<cd-button small ghost label=${t('defaults')} @click=${() => edit('sensors', [...defaults])}></cd-button>` : nothing}${haApply()}</div>
    <h3 class="st-sub" id="setting-mqtt-shared">${t('shared')}</h3>
    ${entities.length ? html`<ul class="settings-chips">${entities.map((n) => html`<li class="settings-chip">${n}</li>`)}</ul>`
      : html`<p class="settings-muted">${s.state === 'connected' ? t('nothing') : t('nothingYet')}</p>`}
    ${s.last_command ? html`<p class="settings-muted">${t('last', { c: s.last_command })}</p>` : nothing}`;
}
