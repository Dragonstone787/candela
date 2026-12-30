// @ts-check
// <cd-sound-field>: the rows of a form that choose a sound and how loud it is
// (docs/develop/api/sound.md, "Sounds"): Windows' own, none, one of Candela's, or a file of the
// user's. Each can be heard here first.
//
//   <cd-sound-field by-windows .value=${rule.sound} .volume=${rule.sound_volume}
//     @change=${(e) => set({ sound: e.currentTarget.value, sound_volume: e.currentTarget.volume })}></cd-sound-field>
//
// It stands in a <cd-form> (or an older .form) across both of its columns. Where
// Candela can't play sounds it shows nothing.
//
// - `value` is the sound's id (`windows` and `none` besides), `volume` percent.
// - `by-windows`: Windows plays its own itself, with its notification, so there is no
//   volume for that one here (an alert's). A deleted sound's place is taken by it.
// - `change` (bubbling) tells that one of them has changed. After a sound was
//   deleted its `detail.deleted` is that sound's id: the service has taken it from
//   everything that had it.
// - loadSounds() reads the list beforehand, so the rows are there at once.

import { api, apiMaybe, LONG_TIMEOUT, reportError, toast } from '../core.js';
import { CdElement } from '../base/element.js';
import { html, nothing, signal } from '../base/lit.js';
import '../kit/button.js';
import { confirmDialog } from '../kit/dialog.js';
import '../kit/file-drop.js';
import '../kit/form-row.js';
import '../kit/layout.js';
import '../kit/select.js';
import '../kit/slider.js';
import { formatList, messages } from '../lib/i18n.js';
import { ACCEPT, FILE_MAX, NONE, ownSound, plays, RATE, soundFile, soundList, VOLUME, WINDOWS, withSound } from '../lib/sounds.js';
import { enc, isObj, uid } from '../lib/util.js';

/** The words it shows, in one place for translations. */
const t = messages('shell.sound', {
  sound: 'Sound',
  windows: 'Windows default',
  none: 'None',
  own: 'Your own',
  add: 'Your own file…',
  gone: 'Deleted sound',
  'name.cascade': 'Cascade',
  'name.chime': 'Chime',
  'name.ambient': 'Ambient',
  'name.simple-1': 'Simple 1',
  'name.simple-2': 'Simple 2',
  'name.decorative-1': 'Decorative 1',
  'name.decorative-2': 'Decorative 2',
  'name.strong': 'Strong',
  'name.alert': 'Alert',
  'name.strong-alert': 'Strong alert',
  'name.urgent': 'Urgent',
  play: 'Play',
  stop: 'Stop',
  delete: 'Delete “{name}”',
  volume: 'Volume',
  choose: 'Choose a sound file, or drop it here',
  chooseHelp: 'MP3, WAV, OGG and the like; the first {n} seconds',
  reading: 'Reading {name}…',
  unreadable: 'Candela can’t read {name}.',
  silent: 'There is nothing to hear in {name}.',
  cut: 'Only the first {n} seconds of {name} are used.',
  notPlayed: 'Couldn’t play the sound',
  deleteTitle: 'Delete “{name}”?',
  deleteText: 'It can’t be undone.',
  deleteUsed: 'In use: {list}. An alert gets Windows’ sound again, messages on the display get none.',
  notDeleted: 'Couldn’t delete “{name}”',
});

/** The list's entry that asks for a file: never a sound's id. */
const ADD = '+';

/** The sounds, as last read, for every field on the page. */
const sounds = signal(/** @type {import('../lib/sounds.js').Sounds | null} */ (null));
/** @type {Promise<void> | null} */
let reading = null;
/** Counts what was added and deleted here: a list read before that is out of date. */
let edits = 0;

/** Reads the list of sounds (again), for the fields on the page and those to come. */
export function loadSounds() {
  const at = edits;
  reading ??= apiMaybe('/api/sounds')
    .then((d) => { if (isObj(d) && at === edits) sounds.value = soundList(d); })
    .catch(() => { /* the fields show what was read before, or nothing */ })
    .finally(() => { reading = null; });
  return reading;
}

/** @param {(list: import('../lib/sounds.js').Sounds) => import('../lib/sounds.js').OwnSound[]} change */
function editOwn(change) {
  edits++;
  if (sounds.value) sounds.value = { ...sounds.value, own: change(sounds.value) };
}

/**
 * The sound in `file`: one channel, or left and right, RATE samples a second.
 * Null when the browser can't read it.
 * @param {File} file
 */
async function decode(file) {
  try {
    const data = await file.arrayBuffer();
    let sound = await new OfflineAudioContext(2, 1, RATE).decodeAudioData(data);
    if (sound.numberOfChannels > 2) {
      // More than two channels are mixed down to left and right.
      const mix = new OfflineAudioContext(2, sound.length, RATE);
      const source = mix.createBufferSource();
      source.buffer = sound;
      source.connect(mix.destination);
      source.start();
      sound = await mix.startRendering();
    }
    return Array.from({ length: sound.numberOfChannels }, (_, i) => sound.getChannelData(i));
  } catch { return null; }
}

export class CdSoundField extends CdElement {
  static properties = {
    value: {},
    volume: { type: Number },
    byWindows: { type: Boolean, attribute: 'by-windows' },
    help: {},
    disabled: { type: Boolean, reflect: true },
    adding: { state: true },
    busy: { state: true },
    problem: { state: true },
    playing: { state: true },
  };

  #id = uid('sound');

  constructor() {
    super();
    this.value = NONE;
    this.volume = VOLUME;
    /** Whether Windows plays its own sound itself. */
    this.byWindows = false;
    /** Help on the sound, behind "?" when it is long. */
    this.help = '';
    this.disabled = false;
    /** The user is asked for a file. */
    this.adding = false;
    /** The name of the file being read. */
    this.busy = '';
    /** What is wrong with the file. */
    this.problem = '';
    /** The sound heard now, while the service plays it. @type {{ id: string } | null} */
    this.playing = null;
  }

  connectedCallback() {
    super.connectedCallback();
    loadSounds();
  }

  disconnectedCallback() {
    super.disconnectedCallback();
    this.#stop();
  }

  /** @param {FocusOptions} [opts] */
  focus(opts) {
    /** @type {import('../kit/select.js').CdSelect | null} */ (this.querySelector('cd-select'))?.focus(opts);
  }

  /** @param {{ deleted?: string }} [detail] */
  #changed(detail = {}) {
    this.dispatchEvent(new CustomEvent('change', { bubbles: true, detail }));
  }

  /** @param {Event} e */
  #choose(e) {
    e.stopPropagation();
    const id = /** @type {any} */ (e.currentTarget).value;
    this.#stop();
    this.problem = '';
    this.adding = id === ADD;
    if (this.adding) this.#bringUp();
    if (this.adding || id === this.value) return;
    this.value = id;
    this.#changed();
  }

  /** Scrolls the file field into view, with what it says: low in a dialog it would be out of sight. */
  #bringUp() {
    requestAnimationFrame(() => this.querySelector('cd-file-drop')?.scrollIntoView({ block: 'nearest' }));
  }

  /** @param {Event} e */
  #loudness(e) {
    e.stopPropagation();
    this.volume = /** @type {any} */ (e.currentTarget).value;
    this.#changed();
  }

  async #play() {
    const now = { id: this.value };
    this.playing = now;
    try {
      // The answer comes when it is over.
      await api.post('/api/sounds/play', { sound: this.value, volume: this.volume }, { timeout: LONG_TIMEOUT });
    } catch (e) {
      if (this.playing === now) reportError(e, t('notPlayed'));
    }
    if (this.playing === now) this.playing = null;
  }

  #stop() {
    if (!this.playing) return;
    this.playing = null;
    api.post('/api/sounds/stop').catch(() => { /* it ends by itself */ });
  }

  /** @param {Event} e */
  async #add(e) {
    e.stopPropagation();
    const zone = /** @type {import('../kit/file-drop.js').CdFileDrop} */ (e.currentTarget);
    const [file] = zone.files;
    zone.files = [];
    if (!file || this.busy) return;
    const life = this.life;
    const most = sounds.value?.limits.max_seconds ?? 0;
    this.problem = '';
    this.busy = file.name;
    try {
      const channels = await decode(file);
      if (life.aborted) return;
      const made = channels && soundFile(channels, RATE, most);
      if (!made) {
        this.problem = t(channels ? 'silent' : 'unreadable', { name: file.name });
        return;
      }
      const kept = await api('POST', `/api/sounds?name=${enc(file.name)}`, new Blob([made.wav]), { timeout: LONG_TIMEOUT });
      editOwn((list) => withSound(list.own, kept));
      if (life.aborted) return;
      const focused = zone.contains(document.activeElement);
      this.value = kept.id;
      this.adding = false;
      this.#changed();
      if (made.cut) toast(t('cut', { n: most, name: file.name }));
      await this.updateComplete;
      if (focused) this.focus();
    } catch (err) {
      this.problem = /** @type {any} */ (err)?.message || String(err);
    } finally {
      this.busy = '';
      this.#bringUp();
    }
  }

  /** @param {string} id */
  async #delete(id) {
    // What has it may have changed since the list was read.
    await loadSounds();
    const sound = sounds.value && ownSound(sounds.value, id);
    if (!sound) return;
    const { name, used_by: used = [] } = sound;
    const message = used.length ? t('deleteUsed', { list: formatList(used) }) : t('deleteText');
    if (!await confirmDialog({ heading: t('deleteTitle', { name }), message })) return;
    this.#stop();
    try {
      await api.del(`/api/sounds/${enc(id)}`);
    } catch (e) {
      reportError(e, t('notDeleted', { name }));
      return;
    }
    editOwn((list) => list.own.filter((s) => s.id !== id));
    if (this.value === id) this.value = this.byWindows ? WINDOWS : NONE;
    this.#changed({ deleted: id });
    await this.updateComplete;
    this.focus();
  }

  /** @param {import('../lib/sounds.js').Sounds} d */
  #options(d) {
    const { value } = this;
    const named = (/** @type {{ id: string, name: string }} */ s) => {
      const key = /** @type {'name.chime'} */ (`name.${s.id}`);
      const name = t(key);
      return { value: s.id, label: name === key ? s.name : name, group: 'Candela' };
    };
    return [
      { value: WINDOWS, label: t('windows') },
      { value: NONE, label: t('none') },
      ...d.built_in.map(named),
      ...d.own.map((s) => ({ value: s.id, label: s.name, group: t('own') })),
      ...(plays(d, value) || value === NONE || value === WINDOWS ? [] : [{ value, label: t('gone') }]),
      { value: ADD, label: t('add') },
    ];
  }

  render() {
    const d = sounds.value;
    if (!d?.supported) return nothing;
    const { value, disabled } = this;
    const heard = !this.adding && (value === WINDOWS || plays(d, value));
    const loud = heard && !(value === WINDOWS && this.byWindows);
    const own = this.adding ? undefined : ownSound(d, value);
    const playing = !!this.playing;
    const pick = html`<cd-stack>
      <div class="sound-line">
        <cd-select control-id=${this.#id} label=${t('sound')} hide-label settle="-1" .options=${this.#options(d)} .value=${this.adding ? ADD : value}
          ?disabled=${disabled || !!this.busy} @change=${(/** @type {Event} */ e) => this.#choose(e)}></cd-select>
        ${heard ? html`<cd-button ghost icon-only icon=${playing ? 'stop' : 'play'} label=${t(playing ? 'stop' : 'play')} data-role="play" ?disabled=${disabled}
          @click=${() => (playing ? this.#stop() : this.#play())}></cd-button>` : nothing}
        ${own ? html`<cd-button ghost icon-only danger icon="trash" label=${t('delete', { name: own.name })} data-role="delete" ?disabled=${disabled}
          @click=${() => this.#delete(own.id)}></cd-button>` : nothing}
      </div>
      ${this.adding ? html`<cd-file-drop label=${t('choose')} help=${t('chooseHelp', { n: d.limits.max_seconds })} accept=${ACCEPT} max-size=${FILE_MAX}
        error=${this.problem} status=${this.busy ? t('reading', { name: this.busy }) : ''} ?disabled=${disabled || !!this.busy}
        @change=${(/** @type {Event} */ e) => this.#add(e)} @reject=${() => this.#bringUp()}></cd-file-drop>` : nothing}
    </cd-stack>`;
    return html`<cd-form>
      <cd-form-row label=${t('sound')} control-id=${this.#id} help=${this.help} .content=${pick}></cd-form-row>
      ${loud ? html`<cd-slider layout="row" label=${t('volume')} min="1" max="100" step="1" unit="%" .value=${this.volume} ?disabled=${disabled}
        @input=${(/** @type {Event} */ e) => e.stopPropagation()} @change=${(/** @type {Event} */ e) => this.#loudness(e)}></cd-slider>` : nothing}
    </cd-form>`;
  }
}
customElements.define('cd-sound-field', CdSoundField);
