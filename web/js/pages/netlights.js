// Lights on the network (WLED, Govee, Nanoleaf, Philips Hue, Elgato, LIFX, Twinkly, Yeelight, WiZ): the dialog that
// adds one, by its address or from a search, the one that chooses a Hue bridge's
// entertainment area and lights, and the Read again and Remove buttons on a
// network light's About menu. The service does the talking (/api/netlights).

import { enc, uid } from '../lib/util.js';
import { api, btn, busy, h, LONG_TIMEOUT, reportError, toast } from '../core.js';
import { html, nothing } from '../base/lit.js';
import { openDialog } from '../kit/dialog.js';
import { pickRow } from '../kit/list.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/form-row.js';
import '../kit/help.js';
import '../kit/input.js';
import '../kit/layout.js';
import '../kit/secret.js';
import '../kit/select.js';
import { confirmDialog } from '../ui.js';
import { messages } from '../lib/i18n.js';

const tr = messages('devices.netlights', {
  'wled.example': '192.168.1.50 or wled-desk.local',
  'wled.help': 'WLED controllers with LED strips or matrices. Candela reads how many LEDs there are and sends the colours over DDP, which needs nothing set up in WLED. When Candela lets go, WLED goes back to its own effect.',
  'govee.first': 'Turn on LAN Control for the light in the Govee Home app (the light’s settings).',
  'govee.help': 'Govee lights with LAN Control. Candela starts with one colour for the whole light; give it segments on its page afterwards for colours along it.',
  'nanoleaf.help': 'Nanoleaf panels (Shapes, Canvas, Elements, Lines, Light Panels). Candela needs a key from the controller, which it only hands out right after its button was held.',
  'nanoleaf.hold': 'Hold the controller’s power button for 5 to 7 seconds, until its lights flash.',
  'nanoleaf.pair': 'Press Pair within 30 seconds.',
  'hue.help': 'Philips Hue bridges. Candela streams to an entertainment area you made in the Hue app and can give other lights a colour, one at a time. It never changes the bridge’s rooms, zones or areas, and puts every light back as it was when it lets go.',
  'hue.press': 'Press the round link button on top of the bridge.',
  'hue.pair': 'Press Pair within 30 seconds. Then choose the entertainment area and lights.',
  'elgato.help': 'Elgato Key Light, Key Light Air, Key Light Mini, Ring Light and Light Strip, with nothing to set up on the light. The Key Lights and the Ring Light make white only: Candela shows each colour as the nearest white they make (warm for reds and oranges, cold for blues) at the colour’s brightness, and black turns them off. The Light Strip shows one colour along its whole length. When Candela lets go, the light goes back to what it showed before. Experimental: not yet tried on a real light.',
  'lifx.help': 'LIFX light strips, Z, Beam and Ceiling lights, with nothing to set up. Experimental: not yet tried on a real light.',
  'twinkly.first': 'Set the light up in the Twinkly app.',
  'twinkly.help': 'Twinkly strings, curtains, trees and other lights. Experimental: not yet tried on a real light.',
  'yeelight.first': 'Turn on LAN Control for the lamp in the Yeelight app.',
  'yeelight.help': 'Yeelight bulbs, light strips, bedside lamps and ceiling lights. For all effects, also turn off “Save light state automatically” there; otherwise the lamp shows still colours or an effect of its own. Experimental: not yet tried on a real lamp.',
  'wiz.first': 'Turn on “Allow local communication” in the WiZ app.',
  'wiz.help': 'WiZ colour lamps and light strips. They may store every change, so they show still colours or an effect of their own. Experimental: not yet tried on a real lamp.',
  enterAddress: 'Enter the light’s IP address or host name.',
  paired: 'Paired with {name}.',
  added: 'Added {name}. Place it under Lighting › Arrange like any device.',
  choose: 'Choose…',
  chooseFull: 'Choose… for {name}: its entertainment area and lights',
  isAdded: 'Added',
  use: 'Use',
  add: 'Add',
  address: 'Address',
  notSearched: 'Not searched yet',
  listening: 'Listening for lights for a few seconds…',
  searchFailed: 'The search didn’t work: {error}',
  searchedFrom: 'Searched from this PC’s addresses:',
  noneAnswered: 'No lights answered. A light on another network part (a guest Wi-Fi, a VLAN) may not hear the search: add it by its address.',
  heading: 'Add a light on the network',
  kind: 'Kind of light',
  experimental: 'Experimental: Candela opens it only with experimental drivers on (Modules).',
  first: 'First',
  lightsHere: 'Lights on this network',
  here: 'On this network',
  aboutSearch: 'About the search',
  searchHelp: 'Candela looks for WLED, Govee, Nanoleaf, Elgato, LIFX, Twinkly, Yeelight and WiZ lights and Hue bridges.',
  search: 'Search the network',
  searching: 'Searching…',
  cancel: 'Cancel',
  pair: 'Pair',
  pairing: 'Pairing…',
  adding: 'Adding…',
  theBridge: 'the bridge',
  readFailed: 'Reading {name} didn’t work: {why}',
  readingAreas: 'Reading {name}’s entertainment areas and lights…',
  area: 'Entertainment area',
  noArea: 'No entertainment area',
  onlyLights: 'Only the lights below, if any',
  busy: 'Another app streams to it',
  light: 'Light',
  inOther: 'In another entertainment area',
  whiteOnly: 'White only: no colours to show',
  aboutAreas: 'About entertainment areas',
  areaHelp: 'Candela streams to one area, 25 frames a second. While it streams, the Hue app and other apps can’t use that area.',
  areaHelp2: 'Make or change areas in the Hue app; Candela never changes them.',
  noAreas: 'This bridge has no entertainment areas yet. Make one in the Hue app (Settings → Entertainment areas), then open this again.',
  otherLights: 'Other lights',
  aboutOther: 'About other lights',
  otherHelp: 'Lights outside the area get Candela’s colours one at a time, about ten changes a second for the whole bridge.',
  noOther: 'No other lights.',
  saved: '{name}: saved. Place it under Lighting › Arrange like any device.',
  chooseHeading: 'Choose what Candela drives on {name}',
  save: 'Save',
  saving: 'Saving…',
  readAgain: 'Read it again',
  read: '{name} read again.',
  lightReadFailed: 'Reading the light failed',
  reading: 'Reading…',
  remove: 'Remove',
  removeAsk: 'Remove {name}?',
  removeHue: 'Candela stops driving it, puts its lights back and forgets its keys. The Hue app still lists Candela until you remove it there. Its place on the layout is kept, for when you add it again.',
  removeLight: 'Candela stops driving it and forgets it (and its key, for Nanoleaf). Its place on the layout is kept, for when you add it again.',
  removed: '{name} removed.',
  removeFailed: 'Removing the light failed',
  chooseArea: 'Choose area and lights',
  hueOnNetwork: 'Hue bridge on the network',
  onNetwork: 'Light on the network',
  readHelpHue: 'Read it again after you changed its entertainment area or lights’ names in the Hue app. When it doesn’t answer, or another app takes the area, Candela keeps trying, and it comes back on its own.',
  readHelp: 'Read it again after you changed its LEDs, panels or name in its own app. When it doesn’t answer, Candela keeps trying, and it comes back on its own.',
  onlyHere: 'Only on the PC Candela runs on.',
  useNamed: 'Use {name}',
  addNamed: 'Add {name}',
  channels: { one: '{n} channel', other: '{n} channels' },
});

/** What each kind needs from the user, in the dialog: `first` to do before adding it, `help` about the kind (behind the "?"). */
const KINDS = [
  {
    id: 'wled', name: 'WLED', get placeholder() { return tr('wled.example'); },
    get help() { return tr('wled.help'); },
  },
  {
    id: 'govee', name: 'Govee', placeholder: '192.168.1.51',
    get first() { return tr('govee.first'); },
    get help() { return tr('govee.help'); },
  },
  {
    id: 'nanoleaf', name: 'Nanoleaf', placeholder: '192.168.1.52', pairs: true,
    get help() { return tr('nanoleaf.help'); },
    steps: () => [tr('nanoleaf.hold'), tr('nanoleaf.pair')],
  },
  {
    id: 'hue', name: 'Philips Hue', placeholder: '192.168.1.53', pairs: true, experimental: true,
    get help() { return tr('hue.help'); },
    steps: () => [tr('hue.press'), tr('hue.pair')],
  },
  {
    id: 'elgato', name: 'Elgato', placeholder: '192.168.1.53', experimental: true,
    get help() { return tr('elgato.help'); },
  },
  {
    id: 'lifx', name: 'LIFX', placeholder: '192.168.1.54', experimental: true,
    get help() { return tr('lifx.help'); },
  },
  {
    id: 'twinkly', name: 'Twinkly', placeholder: '192.168.1.55', experimental: true,
    get first() { return tr('twinkly.first'); },
    get help() { return tr('twinkly.help'); },
  },
  {
    id: 'yeelight', name: 'Yeelight', placeholder: '192.168.1.56', experimental: true,
    get first() { return tr('yeelight.first'); },
    get help() { return tr('yeelight.help'); },
  },
  {
    id: 'wiz', name: 'WiZ', placeholder: '192.168.1.57', experimental: true,
    get first() { return tr('wiz.first'); },
    get help() { return tr('wiz.help'); },
  },
];

const kindOf = (id) => KINDS.find((k) => k.id === id) || KINDS[0];

/** The kinds of light the dialog adds, by id and name (the Modules page's tiles and search). */
export const NET_LIGHT_KINDS = KINDS.map(({ id, name, experimental }) => ({ id, name, experimental: !!experimental }));

/** Network light ids start with their kind: `wled:…`, `govee:…`, `nanoleaf:…`, `hue:…`, `elgato:…`, `lifx:…`, `twinkly:…`, `yeelight:…`, `wiz:…`. */
export const isNetLight = (d) => d?.source === 'network';
const isHueBridge = (id) => String(id || '').startsWith('hue:');

/**
 * Opens the "Add a light on the network" dialog, on `kind` (an id of `NET_LIGHT_KINDS`) when it is given.
 * @param {{ onAdded?: (light: any) => void, kind?: string }} [opts]
 */
export function addNetLightDialog({ onAdded, kind: first = '' } = {}) {
  let kind = kindOf(first);
  let address = '';
  /** What is wrong with the address, or why the light wasn't added. */
  let missing = '';
  let error = '';
  /** The last search: null before any. @type {{ busy?: boolean, error?: string, notes?: string[], found?: any[] } | null} */
  let result = null;
  const part = (/** @type {string} */ sel) => /** @type {any} */ (dlg.querySelector(sel));

  function setKind(/** @type {string} */ id) {
    kind = kindOf(id);
    missing = error = '';
    dlg.requestUpdate();
  }

  async function submit() {
    const host = address.trim();
    error = '';
    missing = host ? '' : tr('enterAddress');
    dlg.requestUpdate();
    if (!host) { part('cd-input').focus(); return; }
    await part('[data-role="add"]').run(async () => {
      try {
        const path = kind.pairs ? '/api/netlights/pair' : '/api/netlights';
        const r = await api.post(path, { kind: kind.id, host }, { timeout: LONG_TIMEOUT });
        dlg.close();
        onAdded?.(r?.light);
        if (kind.id === 'hue' && r?.light?.id) {
          toast(tr('paired', { name: r.light.name || kind.name }), { kind: 'ok' });
          hueChoiceDialog(r.light, { onSaved: () => onAdded?.(r.light) });
        } else {
          toast(tr('added', { name: r?.light?.name || kind.name }), { kind: 'ok' });
        }
      } catch (e) {
        error = e.message || String(e);
        dlg.requestUpdate();
      }
    });
  }

  async function search() {
    result = { busy: true };
    dlg.requestUpdate();
    await part('[data-role="search"]').run(async () => {
      try {
        const r = await api.post('/api/netlights/search', { seconds: 4 }, { timeout: LONG_TIMEOUT });
        result = {
          found: Array.isArray(r?.found) ? r.found : [],
          notes: Array.isArray(r?.notes) ? r.notes : [],
          from: Array.isArray(r?.searched_from) ? r.searched_from.map(String) : [],
        };
      } catch (e) {
        result = { error: e.message };
      }
      dlg.requestUpdate();
    });
  }

  /** A light the search found, with what can be done with it. @param {any} f */
  function foundRow(f) {
    const k = kindOf(f.kind);
    const name = f.name || k.name;
    const use = () => {
      address = f.host || '';
      setKind(k.id);
      if (k.pairs) part('[data-role="add"]').focus();
      else submit();
    };
    const end = f.added && k.id === 'hue' && f.id
      ? html`<cd-button small label=${tr('choose')} full-label=${tr('chooseFull', { name })}
          @click=${() => { dlg.close(); hueChoiceDialog({ id: f.id, name: f.name }, { onSaved: () => onAdded?.() }); }}></cd-button>`
      : f.added ? html`<cd-badge tone="ok">${tr('isAdded')}</cd-badge>`
        : html`<cd-button small label=${k.pairs ? tr('use') : tr('add')} full-label=${tr(k.pairs ? 'useNamed' : 'addNamed', { name })} @click=${use}></cd-button>`;
    return html`<li><div class="kit-pick netl-found">
      <span class="kit-pick-text"><span class="kit-pick-name">${name}</span><span class="kit-pick-sub">${[f.kind_name || k.name, f.model].filter(Boolean).join(' · ')}${f.host
        ? html` · <cd-secret label=${tr('address')} .value=${f.host}></cd-secret>` : nothing}</span></span>
      <span class="kit-pick-end">${end}</span></div></li>`;
  }

  /** What the search says. */
  function results() {
    if (!result) return html`<cd-empty heading=${tr('notSearched')}></cd-empty>`;
    if (result.busy) return html`<p class="help">${tr('listening')}</p>`;
    if (result.error) return html`<cd-note tone="bad" text=${tr('searchFailed', { error: result.error })}></cd-note>`;
    return html`${(result.notes || []).map((n) => html`<cd-note tone="warn" text=${String(n)}></cd-note>`)}${result.found?.length
      ? html`<ul class="kit-picks">${result.found.map(foundRow)}</ul>`
      : html`<p class="help">${tr('noneAnswered')}</p>${result.from?.length
        ? html`<p class="help">${tr('searchedFrom')} ${result.from.map((ip, i) => html`${i ? ', ' : ''}<cd-secret label=${tr('address')} .value=${ip}></cd-secret>`)}</p>`
        : nothing}`}`;
  }

  const dlg = openDialog({
    heading: tr('heading'),
    size: 'm',
    tall: true,
    submit,
    // The addresses here stay blurred until a click: they are this network's.
    body: () => html`<cd-stack gap="l">
      <cd-form>
        <cd-select layout="row" label=${tr('kind')} help=${kind.help} .options=${KINDS.map((k) => ({ value: k.id, label: k.name }))} .value=${kind.id}
          status=${kind.experimental ? tr('experimental') : ''}
          @change=${(/** @type {any} */ e) => setKind(e.target.value)}></cd-select>
        <cd-input autofocus layout="row" label=${tr('address')} private maxlength="253" placeholder=${kind.placeholder} .value=${address} error=${missing}
          @input=${(/** @type {any} */ e) => { address = e.target.value ?? ''; missing = ''; dlg.requestUpdate(); }}></cd-input>
        ${kind.steps || kind.first ? html`<cd-form-row group label=${tr('first')} .content=${kind.steps
    ? html`<ol class="dlg-steps">${kind.steps().map((s) => html`<li>${s}</li>`)}</ol>`
    : html`<p class="dlg-first">${kind.first}</p>`}></cd-form-row>` : nothing}
      </cd-form>
      <div role="alert">${error ? html`<cd-note tone="bad" text=${error}></cd-note>` : nothing}</div>
      <section class="dlg-part" aria-label=${tr('lightsHere')}>
        <div class="dlg-part-head"><h3>${tr('here')} <cd-help label=${tr('aboutSearch')}
          text=${tr('searchHelp')}></cd-help></h3>
          <cd-button small icon="search" data-role="search" label=${tr('search')} busy-label=${tr('searching')} @click=${search}></cd-button></div>
        <div class="dlg-part" aria-live="polite">${results()}</div>
      </section>
    </cd-stack>`,
    footer: () => html`<cd-button label=${tr('cancel')} @click=${() => dlg.close()}></cd-button>
      <cd-button data-role="add" type="submit" primary label=${kind.pairs ? tr('pair') : tr('add')} busy-label=${kind.pairs ? tr('pairing') : tr('adding')}></cd-button>`,
  });
  return dlg;
}

/**
 * Opens the dialog that chooses what Candela drives on a paired Hue bridge: one
 * entertainment area (made in the Hue app) and lights outside it. The service only
 * reads the bridge for it; saving changes nothing on the bridge.
 * @param {{ id: string, name?: string }} light
 * @param {{ onSaved?: () => void }} [opts]
 */
export function hueChoiceDialog(light, { onSaved } = {}) {
  const name = light.name || tr('theBridge');
  const group = uid('huearea');
  /** @type {string | null} */
  let area = null;
  /** @type {Set<string>} */
  const lights = new Set();
  /** What the bridge has: null until it is read. @type {any} */
  let data = null;
  let unread = '';
  let error = '';

  function content() {
    if (unread) return html`<cd-note tone="bad" text=${tr('readFailed', { name, why: unread })}></cd-note>`;
    if (!data) return html`<p class="help" role="status">${tr('readingAreas', { name })}</p>`;
    const areas = Array.isArray(data.areas) ? data.areas : [];
    const all = Array.isArray(data.lights) ? data.lights : [];
    const free = all.filter((/** @type {any} */ l) => !(area && l.areas?.includes(area)));
    const areaRow = (/** @type {any} */ a) => pickRow({
      type: 'radio', name: group, value: a?.id ?? 'none', checked: area === (a?.id ?? null),
      heading: a ? a.name || tr('area') : tr('noArea'),
      description: a ? [tr('channels', { n: a.channels }), (a.lights || []).join(', ')].filter(Boolean).join(' · ') : tr('onlyLights'),
      end: a?.busy ? html`<cd-badge tone="warn">${tr('busy')}</cd-badge>` : null,
      onChange: () => {
        area = a?.id ?? null;
        for (const l of all) if (a && l.areas?.includes(a.id)) lights.delete(l.id);
        dlg.requestUpdate();
      },
    });
    const lightRow = (/** @type {any} */ l) => pickRow({
      checked: lights.has(l.id), disabled: !l.color, heading: l.name || tr('light'),
      description: l.color ? (l.areas?.length ? tr('inOther') : null) : tr('whiteOnly'),
      onChange: (on) => { if (on) lights.add(l.id); else lights.delete(l.id); },
    });
    return html`<section class="dlg-part">
        <div class="dlg-part-head"><h3>${tr('area')} <cd-help label=${tr('aboutAreas')} .text=${[
    tr('areaHelp'),
    tr('areaHelp2')]}></cd-help></h3></div>
        <ul class="kit-picks">${[null, ...areas].map(areaRow)}</ul>
        ${areas.length ? nothing : html`<cd-note text=${tr('noAreas')}></cd-note>`}
      </section>
      <section class="dlg-part">
        <div class="dlg-part-head"><h3>${tr('otherLights')} <cd-help label=${tr('aboutOther')}
          text=${tr('otherHelp')}></cd-help></h3></div>
        ${free.length ? html`<ul class="kit-picks">${free.map(lightRow)}</ul>` : html`<p class="help">${tr('noOther')}</p>`}
      </section>
      <div role="alert">${error ? html`<cd-note tone="bad" text=${error}></cd-note>` : nothing}</div>`;
  }

  async function load() {
    try {
      data = await api.post(`/api/netlights/${enc(light.id)}/hue/choices`, undefined, { timeout: LONG_TIMEOUT });
      area = data?.chosen?.area?.id ?? null;
      for (const l of data?.chosen?.lights || []) lights.add(l.id);
    } catch (e) {
      unread = e.message || String(e);
    }
    dlg.requestUpdate();
    // The choice made has the focus, unless the user went elsewhere meanwhile.
    await dlg.updateComplete;
    if (dlg.contains(document.activeElement)) /** @type {HTMLElement | null} */ (dlg.querySelector('.kit-picks input:checked'))?.focus();
  }

  async function submit() {
    // Nothing to save before the bridge's areas and lights are read.
    if (!data) return;
    error = '';
    await /** @type {any} */ (dlg.querySelector('[data-role="save"]')).run(async () => {
      try {
        await api.put(`/api/netlights/${enc(light.id)}/hue`, { area, lights: [...lights] }, { timeout: LONG_TIMEOUT });
        toast(tr('saved', { name }), { kind: 'ok' });
        dlg.close();
        onSaved?.();
      } catch (e) {
        error = e.message || String(e);
        dlg.requestUpdate();
      }
    });
  }

  const dlg = openDialog({
    heading: tr('chooseHeading', { name }),
    size: 'm',
    tall: true,
    submit,
    body: () => html`<cd-stack gap="l">${content()}</cd-stack>`,
    footer: () => html`<cd-button autofocus label=${tr('cancel')} @click=${() => dlg.close()}></cd-button>
      <cd-button data-role="save" type="submit" primary label=${tr('save')} busy-label=${tr('saving')} ?disabled=${!data}></cd-button>`,
  });
  load();
  return dlg;
}

/**
 * Whether what a network light says asks for Read it again (its Hue area or its
 * panels or LEDs changed). @param {any} d @param {unknown} text
 */
export const asksReadAgain = (d, text) => isNetLight(d) && /\bread it again\b/i.test(String(text || ''));

/** Read it again's words: the button's and the one while it reads. */
export const readAgainWords = () => ({ label: tr('readAgain'), busy: tr('reading') });

/**
 * Reads a network light again and opens it with what it says; true when that worked.
 * @param {any} d  The device.
 */
export async function readLightAgain(d) {
  try {
    const r = await api.post(`/api/netlights/${enc(d.id)}/read`, undefined, { timeout: LONG_TIMEOUT });
    toast(tr('read', { name: r?.light?.name || d.name }), { kind: 'ok' });
    return true;
  } catch (e) {
    reportError(e, tr('lightReadFailed'));
    return false;
  }
}

/**
 * The About menu's part for a network light: its address, Read again and Remove.
 * @param {any} d  The device.
 * @param {{ here: boolean, onRemoved?: () => void, onRead?: () => void }} opts
 */
export function netLightSection(d, { here, onRemoved, onRead }) {
  const read = btn(tr('readAgain'), async () => {
    await busy(read, async () => {
      if (await readLightAgain(d)) onRead?.();
    }, tr('reading'));
  }, { sm: true, icon: 'refresh', disabled: !here });
  const remove = btn(tr('remove'), async () => {
    const ok = await confirmDialog({
      title: tr('removeAsk', { name: d.name }),
      message: isHueBridge(d.id)
        ? tr('removeHue')
        : tr('removeLight'),
      confirm: tr('remove'),
    });
    if (!ok) return;
    try {
      await api.del(`/api/netlights/${enc(d.id)}`, { timeout: LONG_TIMEOUT });
      toast(tr('removed', { name: d.name }), { kind: 'ok' });
      onRemoved?.();
    } catch (e) { reportError(e, tr('removeFailed')); }
  }, { sm: true, danger: true, icon: 'trash', disabled: !here });
  const hue = isHueBridge(d.id);
  const choose = hue
    ? btn(tr('chooseArea'), () => hueChoiceDialog(d, { onSaved: () => onRead?.() }), { sm: true, icon: 'edit', disabled: !here })
    : null;
  const section = h('section', { class: 'card pad stack' },
    h('h3', { class: 'side-h' }, hue ? tr('hueOnNetwork') : tr('onNetwork')),
    h('p', { class: 'help' }, hue
      ? tr('readHelpHue')
      : tr('readHelp')),
    h('div', { class: 'inline' }, choose, read, remove),
    here ? null : h('p', { class: 'help' }, tr('onlyHere')));
  // What the light said when it started (a changed LED count, WLED's own
  // brightness, a Govee light that is off) comes with the device read back: added
  // to the menu's Capabilities once the section is in place.
  if (d.status?.state === 'running') {
    setTimeout(async () => {
      try {
        const fresh = await api.post(`/api/devices/${enc(d.id)}/refresh`);
        const list = section.isConnected ? section.parentElement?.querySelector('ul.caps') : null;
        if (!list) return;
        const shown = new Set([...list.children].map((li) => li.textContent));
        for (const n of fresh?.capabilities?.notes || []) if (!shown.has(n)) list.append(h('li', {}, n));
      } catch { /* the notes stay as they were when the device opened */ }
    }, 0);
  }
  return section;
}
