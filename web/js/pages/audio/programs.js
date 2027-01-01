// @ts-check
// The Audio page's programs and ChatMix (`/api/audio/apps`, `/api/audio/chatmix`,
// docs/develop/api/audio-programs.md "Programs, ChatMix and game profiles"), in the overview's
// Programs:
//
// - ChatMix: its switch in the section's head; while it is on, a slim bar
//   under the head: the slider from all game to all chat with each side's
//   share, where the value comes from (set here, a headset's dial, a game
//   profile, which then holds the slider), the headset's dial once one is
//   found, "?" for what it does; a hint while no program is tagged Game or
//   Chat, and the problems in plain words.
// - Quieter music while someone talks in voice chat: its switch beside ChatMix's
//   (where the service can tell), and while it is on a bar of its own: the level
//   music goes down to, and whether someone talks.
// - A program's "Plays on" (the output Windows plays it on, kept by Candela)
//   and its Game, Chat or Music tag: choices in its row's ⋯ menu, the tag also
//   as a chip in the row (what ChatMix does to it as its title). Its volume
//   and mute are the row's Me fader.
// - The programs that play but aren't channels of the stream mix, as rows
//   after the channels: their level, their volume with mute as Me, and in the
//   Stream column "Add to stream" (it makes it a channel) where the stream mix
//   can; then those Candela remembers that aren't running, with what is kept
//   for them.
// - A row's picture: the program's own icon where the service has one
//   (`icon` of `/api/audio/apps`: Windows reads it from the program's file),
//   else the game's icon where the games' catalogue found one, else its
//   initials (strip.js).
// - On "You hear on": the headset or microphone Candela runs that the output
//   belongs to, with its battery, and the game profile that set it.
//
// Nothing shows until the service answers and says it can set the programs
// here (`supported`). Asked every two seconds while the page shows. Changes
// from this PC only; a change of output or tag has Undo in its toast, a volume
// counts once the fader is let go.

import { html, live, nothing, repeat } from '../../base/lit.js';
import { icon } from '../../base/element.js';
import { api } from '../../lib/api.js';
import { isObj } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import {
  TAGS, appsSupported, batteryText, chatmixOf, chatmixSource, chatmixState, linkedHref, looseProgramsOf, outputChoices, outputsOf, wherePlays,
  percent, problemsOf, programOf, programsOf, quietMusicOf, sharesText, tagName,
} from '../../lib/audio-apps.js';
import { poll } from '../../ui.js';
import { toast } from '../../kit/toast.js';
import '../../kit/button.js';
import '../../kit/select.js';
import '../../kit/slider.js';
import '../../kit/switch.js';
import '../../kit/help.js';
import { avatar, fader, moreMenu, noFader, tagChip } from './strip.js';
import { actions } from '../../kit/menu.js';
import { here, save } from '../settings/store.js';

/** @typedef {import('../../lib/audio-apps.js').AppProgram} AppProgram */
/** @typedef {import('../../lib/mixes.js').MixChannel} MixChannel */
/** @typedef {import('../../base/lit.js').ReactiveController} ReactiveController */

/** The words (lib/i18n.js), in one place. */
const t = messages('audio.programs', {
  chatmix: 'ChatMix',
  chatmixText: 'Turns the programs tagged Game and Chat against each other: towards Game the Chat programs go quieter, towards Chat the Game programs do. Music and untagged programs stay as they are.',
  offText: 'Off: every program plays at its own level',
  about: 'About ChatMix',
  dialShort: 'Dial',
  balance: 'ChatMix, from game to chat',
  game: 'Game',
  chat: 'Chat',
  held: 'A game profile holds ChatMix while its game is in front; the slider counts again after.',
  dial: 'Use the dial on {name}',
  dialText: 'The headset’s ChatMix dial moves the value; the slider wins until the dial moves again.',
  noTags: 'No program is tagged Game or Chat yet: tag them from a row’s ⋯.',
  problems: 'What went wrong lately',
  turnedOn: 'ChatMix is on',
  turnedOff: 'ChatMix is off: every program plays at its own level',
  dialOn: 'The headset’s dial moves ChatMix',
  dialOff: 'The headset’s dial no longer moves ChatMix',
  quiet: 'Quieter music',
  quietOff: 'Off: music keeps its level while someone talks in voice chat',
  quietText: 'While someone talks in a program tagged Chat, programs tagged Music fade down to this level, and back up after. Candela only looks at how loud the chat plays: nothing is recorded, and your own voice doesn’t count.',
  aboutQuiet: 'About quieter music',
  quietLevel: 'Music’s level while someone talks',
  quietNow: 'Music {percent}',
  talking: 'Someone talks',
  nobodyTalks: 'Nobody talks',
  noMusicTags: 'It needs a program tagged Chat and one tagged Music: tag them from a row’s ⋯.',
  quietTurnedOn: 'Music goes quieter while someone talks',
  quietTurnedOff: 'Music keeps its level while someone talks',
  playsOn: 'Plays on',
  tag: 'ChatMix',
  movedTo: '{name} plays on {output}',
  tagged: '{name} is tagged {tag}',
  untagged: '{name} has no tag',
  notInMix: 'Only you hear it',
  notInMixText: 'Only you hear it: not in the stream mix.',
  addToStream: 'Add to stream',
  addToStreamOf: 'Add {name} to the stream mix',
  program: 'Program',
  playsOnName: 'On {name}',
  playsElsewhere: 'Plays on {name}, chosen {chosen}',
  'elsewhere.notConnected': '{chosen} isn’t connected',
  'elsewhere.restart': 'start {program} again to move it',
  notRunning: 'Not running',
  kept: 'Its output and tag are kept for its next run.',
  silent: 'Not playing now',
  volumeOf: '{name}: volume',
  muteOf: 'Mute {name}',
  level: '{name} level',
  battery: 'Battery {text}',
  linkedTitle: '{name} on the Devices page',
  setBy: 'Set by {name}’s game profile',
  couldnt: 'Couldn’t {what}: {why}',
  'what.volume': 'change {name}’s volume',
  'what.mute': 'mute {name}',
  'what.move': 'move {name}',
  'what.tag': 'tag {name}',
  'what.chatmix': 'change ChatMix',
  'what.quiet': 'change quieter music',
  'what.change': 'change it',
});

/**
 * The programs and ChatMix of the Audio page's overview.
 * @implements {ReactiveController}
 */
export class AudioPrograms {
  /**
   * @param {import('../../base/element.js').CdElement & { route?: string[] }} host
   * @param {{ profileName: () => string, outputBy: () => string }} profiles  The game profile that applies now: its name, and the output it set ('' none).
   */
  constructor(host, profiles) {
    this.host = host;
    this.profiles = profiles;
    host.addController(this);
    /** `GET /api/audio/apps`, or null until it answers (and when it can't). @type {any} */
    this.apps = null;
    /** `GET /api/audio/chatmix`, or null. @type {any} */
    this.chatmix = null;
    /** When to ask again (ms); Infinity with a service without them. */
    this.nextAt = 0;
    /** Changes on their way, and how many were sent: an answer asked for before one is left out. */
    this.changing = 0;
    this.sent = 0;
    /** @type {{ now: () => void } | null} */
    this.refresh = null;
    /** The games' icons by their program file, once asked for. @type {Map<string, string> | null} */
    this.icons = null;
  }

  hostConnected() {
    this.nextAt = 0;
    this.refresh = poll(() => this.#ask(), 500, this.host.life);
  }

  /** Asks again now (the page opened). */
  now() {
    if (this.nextAt !== Infinity) this.nextAt = 0;
    this.refresh?.now();
  }

  async #ask() {
    // This PC's only: they name the programs that run.
    if (Date.now() < this.nextAt || !here()) return;
    this.nextAt = Date.now() + 1900;
    const sent = this.sent;
    const [apps, chatmix] = await Promise.all([
      api.get('/api/audio/apps').catch((e) => ({ failed: true, missing: e?.missing === true })),
      api.get('/api/audio/chatmix').catch(() => null),
    ]);
    if (!this.host.isConnected) return;
    // A service without them: asked no more. Another problem: asked again later, nothing shown meanwhile.
    if (apps?.failed) {
      if (apps.missing) this.nextAt = Infinity;
      else this.nextAt = Date.now() + 5000;
    }
    if (this.changing || sent !== this.sent) return;
    this.apps = apps?.failed ? null : apps;
    this.chatmix = chatmix;
    this.host.requestUpdate();
  }

  /** Whether the programs can be set here. */
  supported() {
    return appsSupported(this.apps);
  }

  /** The programs as the service lists them. */
  list() {
    return programsOf(this.apps);
  }

  /**
   * Sends a change and takes the answer; only the newest change's answer is
   * taken. `row` and `undo` make it a setting's change, with "Saved" and Undo
   * in its toast; without, a toast says only when it failed.
   * @param {() => Promise<any>} fn @param {(r: any) => void} take
   * @param {{ row?: string, done?: string, undo?: () => unknown, what?: string }} [o]
   */
  async #change(fn, take, { row = '', done = '', undo, what = t('what.change') } = {}) {
    this.changing += 1;
    const mine = ++this.sent;
    this.host.requestUpdate();
    const run = async () => {
      const r = await fn();
      if (isObj(r) && mine === this.sent) take(r);
    };
    if (row) await save(row, run, { done, undo });
    else {
      try { await run(); } catch (e) { toast(t('couldnt', { what, why: /** @type {any} */ (e).message }), { kind: 'error' }); }
    }
    this.changing -= 1;
    this.nextAt = 0;
    this.host.requestUpdate();
  }

  /**
   * Changes a program (`PATCH /api/audio/apps/{exe}`), shown at once.
   * @param {string} exe @param {Record<string, unknown>} change @param {{ row?: string, done?: string, undo?: Record<string, unknown>, what?: string }} [o]
   */
  setProgram(exe, change, { row = '', done = '', undo, what } = {}) {
    const local = (/** @type {Record<string, unknown>} */ c) => {
      const p = { ...c };
      if ('output' in p) { p.output = p.output ?? null; }
      return p;
    };
    if (isObj(this.apps) && Array.isArray(this.apps.programs)) {
      this.apps = { ...this.apps, programs: this.apps.programs.map((/** @type {any} */ p) => (isObj(p) && String(p.exe).toLowerCase() === exe ? { ...p, ...local(change) } : p)) };
    }
    return this.#change(() => api.patch(`/api/audio/apps/${encodeURIComponent(exe)}`, change), (r) => {
      if (!isObj(r.program) || !isObj(this.apps) || !Array.isArray(this.apps.programs)) return;
      const list = this.apps.programs;
      const i = list.findIndex((/** @type {any} */ p) => isObj(p) && String(p.exe).toLowerCase() === exe);
      this.apps = { ...this.apps, programs: i < 0 ? [...list, r.program] : list.map((/** @type {any} */ p, /** @type {number} */ j) => (j === i ? r.program : p)) };
    }, { row, done, what, undo: undo ? () => this.setProgram(exe, undo, { row, done: '', what }) : undefined });
  }

  /**
   * Changes ChatMix (`PATCH /api/audio/chatmix`), shown at once.
   * @param {Record<string, unknown>} change @param {{ row?: string, done?: string, what?: string, undo?: Record<string, unknown> }} [o]
   */
  setChatmix(change, { row = '', done = '', what = t('what.chatmix'), undo } = {}) {
    if (isObj(this.chatmix)) this.chatmix = { ...this.chatmix, ...(isObj(change.quiet_music) ? { quiet_music: { ...this.chatmix.quiet_music, ...change.quiet_music } } : {}), ...('dial' in change ? { dial: { ...this.chatmix.dial, use: change.dial } } : {}), ...('enabled' in change ? { enabled: change.enabled } : {}), ...('value' in change ? { value: change.value, setting: change.value } : {}) };
    return this.#change(() => api.patch('/api/audio/chatmix', change), (r) => { this.chatmix = r; },
      { row, done, what, undo: undo ? () => this.setChatmix(undo, { row, what }) : undefined });
  }

  /* ─── What the overview shows ─── */

  /**
   * A program's picture: its own icon where the service has one
   * (`/api/audio/apps`), else the game's icon Candela found for it
   * (`/api/games/catalog`), else ''.
   * @param {string} exe
   */
  iconOf(exe) {
    const own = programOf(this.apps, exe)?.icon;
    if (own) return own;
    if (this.icons === null && here()) {
      this.icons = new Map();
      api.get('/api/games/catalog').then((v) => {
        for (const g of Array.isArray(v?.games) ? v.games : []) {
          if (isObj(g) && typeof g.process === 'string' && typeof g.icon === 'string' && g.icon.startsWith('/api/games/icons/')) {
            this.icons?.set(g.process.toLowerCase(), g.icon);
          }
        }
        if (this.icons?.size) this.host.requestUpdate();
      }).catch(() => {});
    }
    return this.icons?.get(exe.toLowerCase()) ?? '';
  }

  /** ChatMix's switch, in the Programs head; nothing until it answers and the programs can be set. */
  chatmixSwitch() {
    const cm = chatmixOf(this.chatmix);
    if (!cm || !this.supported()) return nothing;
    return html`<cd-switch class="cm-on" label=${t('chatmix')} data-role="cm-on" .checked=${live(cm.enabled)} ?disabled=${!here()} title=${cm.enabled ? nothing : t('offText')}
      @change=${(/** @type {Event} */ e) => {
        const on = /** @type {any} */ (e.currentTarget).checked;
        this.setChatmix({ enabled: on }, { row: 'chatmix-on', done: on ? t('turnedOn') : t('turnedOff'), undo: { enabled: !on } });
      }}></cd-switch>`;
  }

  /** Quieter music's switch, beside ChatMix's; nothing where the service can't tell talk. */
  quietSwitch() {
    const q = quietMusicOf(this.chatmix);
    if (!q || !this.supported()) return nothing;
    return html`<cd-switch class="cm-on" label=${t('quiet')} data-role="qm-on" .checked=${live(q.enabled)} ?disabled=${!here()} title=${q.enabled ? nothing : t('quietOff')}
      @change=${(/** @type {Event} */ e) => {
        const on = /** @type {any} */ (e.currentTarget).checked;
        this.setChatmix({ quiet_music: { enabled: on } }, { row: 'quiet-on', what: t('what.quiet'), done: on ? t('quietTurnedOn') : t('quietTurnedOff'), undo: { quiet_music: { enabled: !on } } });
      }}></cd-switch>`;
  }

  /** Quieter music's slim bar while it is on: the level music goes down to, whether someone talks, and "?"; then a hint while a tag is missing. */
  quietBar() {
    const q = quietMusicOf(this.chatmix);
    if (!q?.enabled || !this.supported()) return nothing;
    return html`<div class="cm-bar" id="set-quiet-music" data-role="qm-bar">
      <div class="cm-balance">
        <cd-slider class="cm-slider mx-bubble" label=${t('quietLevel')} hide-label min="0" max="100" step="1" unit="%" .value=${q.level} ?disabled=${!here()}
          data-role="qm-level" @change=${(/** @type {Event} */ e) => {
            const level = Math.round(Number(/** @type {any} */ (e.currentTarget).value));
            this.setChatmix({ quiet_music: { level } }, { what: t('what.quiet') });
          }}></cd-slider>
      </div>
      <span class="cm-shares" data-role="qm-now">${t('quietNow', { percent: percent(q.level / 100) })}</span>
      ${q.active ? html`<span class="audio-chip" data-role="qm-state">${q.talking ? t('talking') : t('nobodyTalks')}</span>` : nothing}
      <cd-help label=${t('aboutQuiet')} .text=${t('quietText')}></cd-help>
    </div>
    ${q.tagged ? nothing : html`<p class="au-hint settings-muted" data-role="qm-no-tags">${t('noMusicTags')}</p>`}`;
  }

  /**
   * ChatMix's slim bar under the Programs head while it is on: the slider from
   * Game to Chat with each side's share, where the value comes from, the
   * headset's dial, and "?" for what it does; then a hint while no program is
   * tagged Game or Chat, and the last problems (shown while it is off too).
   */
  chatmixBar() {
    const cm = chatmixOf(this.chatmix);
    if (!cm || !this.supported()) return nothing;
    const off = !here();
    const held = cm.source === 'game_profile';
    const problems = problemsOf(this.chatmix, false);
    return html`${cm.enabled ? html`<div class="cm-bar" id="set-chatmix" data-role="cm-bar">
      <div class="cm-balance" data-role="cm-balance">
        <span class="cm-end game" aria-hidden="true">${t('game')}</span>
        <cd-slider class="cm-slider mx-bubble" label=${t('balance')} hide-label min="-100" max="100" step="1" .value=${cm.value} ?disabled=${off || held}
          data-role="cm-value" @change=${(/** @type {Event} */ e) => {
            const value = Math.round(Number(/** @type {any} */ (e.currentTarget).value));
            this.setChatmix({ value });
          }}></cd-slider>
        <span class="cm-end chat" aria-hidden="true">${t('chat')}</span>
      </div>
      <span class="cm-shares" data-role="cm-shares" title=${held ? t('held') : nothing}>${sharesText(cm.value)}</span>
      <span class="audio-chip" data-role="cm-source">${chatmixSource(cm, this.profiles.profileName())}</span>
      ${cm.dial ? html`<span class="cm-dial" title=${t('dial', { name: cm.dial.name })}><span aria-hidden="true">${t('dialShort')}</span><cd-switch label=${t('dial', { name: cm.dial.name })} hide-label
        data-role="cm-dial" .checked=${live(cm.dialUse)} ?disabled=${off}
        @change=${(/** @type {Event} */ e) => {
          const on = /** @type {any} */ (e.currentTarget).checked;
          this.setChatmix({ dial: on }, { row: 'chatmix-dial', done: on ? t('dialOn') : t('dialOff'), undo: { dial: !on } });
        }}></cd-switch></span>` : nothing}
      <cd-help label=${t('about')} .text=${[t('chatmixText'), ...(cm.dial ? [t('dialText')] : []), ...(held ? [t('held')] : [])]}></cd-help>
    </div>` : nothing}
    ${cm.enabled && cm.tagged === 0 ? html`<p class="au-hint settings-muted" data-role="cm-no-tags">${t('noTags')}</p>` : nothing}
    ${problems.length ? html`<ul class="au-hint cm-problems" data-role="cm-problems" aria-label=${t('problems')}>
      ${problems.map((p) => html`<li class="settings-warn">${p}</li>`)}</ul>` : nothing}`;
  }

  /** The program a channel of the stream mix plays, or one made up from the channel. @param {MixChannel} c */
  programFor(c) {
    if (c.kind !== 'app' || !this.supported()) return null;
    return programOf(this.apps, c.source) ?? /** @type {AppProgram} */ ({
      exe: c.source.toLowerCase(), name: c.name, running: false, playing: false, volume: null, heard: null, muted: false,
      output: '', outputName: '', outputConnected: true, tag: '', chatmix: 'off', share: 1,
    });
  }

  /**
   * A program's choices in its row's ⋯ menu: Plays on (the outputs) and its
   * ChatMix tag, each a group of choices; a change has Undo in its toast.
   * @param {AppProgram} p
   * @returns {import('../../kit/menu.js').MenuItem[]}
   */
  menuItems(p) {
    const outs = outputChoices(this.apps, p);
    const row = `audio-app-${p.exe}`;
    return [
      { group: t('playsOn') },
      ...outs.map((o) => ({
        label: o.label, value: `output:${o.value}`, radio: true, checked: o.value === p.output,
        run: () => {
          if (o.value === p.output) return;
          this.setProgram(p.exe, { output: o.value || null }, { row, done: t('movedTo', { name: p.name, output: o.label }), undo: { output: p.output || null }, what: t('what.move', { name: p.name }) });
        },
      })),
      { group: t('tag') },
      ...TAGS.map((x) => ({
        label: x.label, value: `tag:${x.value}`, radio: true, checked: x.value === p.tag,
        run: () => {
          if (x.value === p.tag) return;
          const done = x.value ? t('tagged', { name: p.name, tag: tagName(x.value) }) : t('untagged', { name: p.name });
          this.setProgram(p.exe, { tag: x.value || null }, { row, done, undo: { tag: p.tag || null }, what: t('what.tag', { name: p.name }) });
        },
      })),
    ];
  }

  /** The tag's chip of a program, with what ChatMix does to it as its title. @param {AppProgram | null} p */
  tagChip(p) {
    return p ? tagChip(p.tag, chatmixState(p)) : nothing;
  }

  /**
   * A program that plays but is no channel, as a row: its level, its volume
   * as the Me fader, and "Add to stream" where the stream mix can take it.
   * @param {AppProgram} p @param {boolean} off @param {((p: AppProgram) => void) | null} add
   */
  #row(p, off, add) {
    const canSet = p.running && p.volume !== null;
    const where = wherePlays(p, outputsOf(this.apps));
    const away = !!where?.chosen;
    let detail = p.running ? (p.playing ? (where ? t('playsOnName', { name: where.on }) : t('program')) : t('silent')) : t('kept');
    if (where && away) {
      detail = t('playsElsewhere', { name: where.on, chosen: where.chosen });
      if (where.why) detail += ` (${t(`elsewhere.${where.why}`, { chosen: where.chosen, program: p.name })})`;
    }
    const menu = { name: p.name, items: () => this.menuItems(p) };
    return html`<li class=${`au-row${p.running ? '' : ' gone'}`} data-program=${p.exe} ${actions(off ? null : menu)}>
      <div class="au-name">
        ${avatar({ kind: 'app', name: p.name, src: this.iconOf(p.exe) })}
        <span class="au-text"><span class="au-title" title=${p.name === p.exe ? p.name : `${p.name} · ${p.exe}`}>${p.name}</span>
          <small class=${away ? 'au-away' : 'settings-muted'} title=${detail} data-role=${`ap-where-${p.exe}`}>${detail}</small></span>
      </div>
      <div class="au-level">${canSet ? html`<span class="audio-level" data-level=${`app:${p.exe}`} role="meter" aria-label=${t('level', { name: p.name })}
        aria-valuemin="0" aria-valuemax="100" aria-valuenow="0"><span></span></span>` : html`<span class="audio-level off" aria-hidden="true"><span></span></span>`}</div>
      <div class="au-me">${canSet ? fader({
        which: 'volume', label: t('volumeOf', { name: p.name }), muteLabel: t('muteOf', { name: p.name }), f: { level: p.volume ?? 1, muted: p.muted }, off,
        role: `ap-volume-${p.exe}`, muteRole: `ap-mute-${p.exe}`,
        onLevel: (level) => this.setProgram(p.exe, { volume: level }, { what: t('what.volume', { name: p.name }) }),
        onMute: () => this.setProgram(p.exe, { muted: !p.muted }, { what: t('what.mute', { name: p.name }) }),
      }) : noFader('monitor', t('notRunning'))}</div>
      <div class="au-stream">${add && p.running ? html`<cd-button class="au-add" small ghost icon="plus" label=${t('addToStream')}
        full-label=${t('addToStreamOf', { name: p.name })} title=${t('notInMixText')} ?disabled=${off} data-role=${`ap-add-${p.exe}`} @click=${() => add(p)}></cd-button>`
        : noFader('stream', t('notInMix'))}</div>
      <div class="au-state">${this.tagChip(p)}</div>
      <div class="au-end">${moreMenu(menu, `ap-menu-${p.exe}`, off)}</div>
    </li>`;
  }

  /**
   * The programs that play but aren't channels of the stream mix (then those
   * remembered that aren't running), as rows after the channels; nothing
   * until the service answers.
   * @param {string[]} channels  The program files of the stream mix's channels.
   * @param {((p: AppProgram) => void) | null} add  Makes a program a channel; null where the stream mix can't.
   */
  rows(channels, add) {
    if (!this.supported()) return nothing;
    const off = !here();
    return repeat(looseProgramsOf(this.list(), channels), (p) => p.exe, (p) => this.#row(p, off, add));
  }

  /** How many rows rows() shows. @param {string[]} channels */
  rowCount(channels) {
    return this.supported() ? looseProgramsOf(this.list(), channels).length : 0;
  }

  /**
   * On "You hear on": the device Candela runs that the output belongs to, with
   * its battery, and the game profile that made it the default.
   */
  meOutput() {
    if (!this.supported()) return nothing;
    const heard = outputsOf(this.apps).find((d) => d.default);
    if (!heard) return nothing;
    const l = heard.linked;
    const bat = l ? batteryText(l.battery) : '';
    const by = this.profiles.outputBy() === heard.id ? this.profiles.profileName() : '';
    if (!l && !by) return nothing;
    return html`<span class="ap-heard-extra" data-role="mx-heard-linked">
      ${l ? html`<a class="audio-chip" href=${linkedHref(l)} title=${t('linkedTitle', { name: l.name })}>${icon(l.kind === 'microphone' ? 'mic' : 'k-headset', 'audio-device-icon')}${l.name}</a>` : nothing}
      ${bat ? html`<span class="audio-chip" data-role="mx-heard-battery">${t('battery', { text: bat })}</span>` : nothing}
      ${by ? html`<span class="audio-chip ok" data-role="mx-heard-profile">${t('setBy', { name: by })}</span>` : nothing}
    </span>`;
  }
}
