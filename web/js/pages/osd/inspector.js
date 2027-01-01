// The On-screen display page's inspector (pages/osd.js): the selected layer or
// group, on the right of the preview. Its head holds the kind, the name (edited
// in place) and Remove; jump links to its sections; then the sections, which
// scroll on their own so the preview stays in view while a value changes:
//
// - a layer: Items (metrics, items.js), Song (now playing), Volume or
//   Notifications; Shows in; Place (its group, the point of the screen, the
//   distance, the monitor); Look; Background (in a group: the group's, or its own).
// - a group: Layers (in order, up and down, take one out, put one in, add one;
//   a main group's sub-groups among them); Shows in; Place with its
//   arrangement (a sub-group: its main group, and the main group's arrangement
//   or its own); Look; Background (one plate around all or one per item; a
//   sub-group: the main group's, or its own).
// - nothing: what can be added.
//
// Explanations sit behind "?" (cd-help) beside a section's or a row's name.

import { debounce, isObj, uid } from '../../lib/util.js';
import { messages } from '../../lib/i18n.js';
import {
  ALIGNS, ANCHORS, BACKGROUNDS, BACKGROUND_PRESETS, DIRECTIONS, anchorName, backgroundOf, directionName, directionTitle, groupItems, groupKey,
  groupLook, groupOf, groupRule, hasProgram, kindName, layerName, monitorOf, monitorWord, offsetFor, parentOf, presetName, presetOf, subgroupsOf, whenText,
} from '../../lib/osd.js';
import { knownGames, pickPrograms, programChips } from '../../editors/program-picker.js';
import { btn, fill, h, icon, iconBtn, keepFocus, reducedMotion } from '../../core.js';
import { colorField, fader, note, numberInput, segmented, selectInput, switchInput } from '../../ui.js';
import { setActions } from '../../kit/menu.js';
import { NONE, VOLUME } from '../../lib/sounds.js';
import { screenName } from '../../lib/reading-names.js';
import '../../editors/sound-field.js';
import { itemsSection } from './items.js';
import { KIND_ICON } from './rail.js';
import '../../kit/help.js';

/** The words it shows, in one place for translations. */
const t = messages('osd.layer', {
  inspector: 'Selected layer',
  sections: 'Sections',
  nameLayer: 'Name of the layer',
  nameGroup: 'Name of the group',
  group: 'Group',
  remove: 'Remove {name}',
  removeLayerTitle: 'Remove the layer',
  removeGroupTitle: 'Remove the group (its layers stay)',
  subgroup: 'Sub-group',
  newer: 'Newer',
  newerNote: 'A newer version of Candela made this layer; this one keeps it as it is.',
  about: 'About {name}',
  // Nothing selected.
  add: 'Add',
  addList: 'What can be added',
  // Shows in.
  showsIn: 'Shows in',
  over: 'Over',
  likeGroup: 'Like its group',
  always: 'Always',
  inGames: 'Fullscreen and games',
  onlyIn: 'Only in…',
  allBut: 'All but…',
  games: 'Games',
  notIn: 'Not in',
  chooseGames: 'Choose games',
  changeGames: 'Change games',
  gamesFor: 'Games for {name}',
  theGroup: 'the group',
  theLayer: 'the layer',
  pickExcept: 'It shows over every program but these.',
  pickOnly: 'It shows only over these programs.',
  noGame: 'No game yet',
  helpGroupWhen: 'Its layers follow this unless a layer chooses for itself. A program named here also lets the display show over it when “Over” in the display settings allows only some.',
  helpInGroup: 'In the group {name}: “Like its group” follows it ({when}); “Always” shows it in every game, at the group’s place.',
  helpSubWhen: 'In {name}: “Like its group” follows it ({when}). Its layers follow this unless a layer chooses for itself. When none of its layers shows, it takes no room: the rest close up.',
  helpOwnWhen: 'A layer on its own shows over every program the display shows over, or only in the games you choose.',
  helpInGames: '“Fullscreen and games”: over a window that fills its monitor, and over an installed game, also in a window. Only where the display itself shows.',
  // Place.
  place: 'Place',
  helpPlace: 'Or drag it in the preview, or move it with the arrow keys there (Shift: ten pixels).',
  onItsOwn: 'On its own',
  subIn: '{group} › {name}',
  newGroup: 'New group…',
  editGroup: 'Edit the group {name}',
  from: 'From',
  point: 'Point of the screen',
  distance: 'Distance',
  helpDistance: 'In pixels at 100 % display scaling, inwards from the edge; from the middle, negative is left or up.',
  across: 'Horizontal distance in pixels',
  down: 'Vertical distance in pixels',
  monitor: 'Monitor',
  gameMonitor: 'The game’s monitor',
  primary: 'Primary monitor',
  monitorName: '{name} · {width}×{height}',
  monitorPrimary: '{name} · {width}×{height} (primary)',
  notConnected: '{id} (not connected)',
  // Arrangement.
  layout: 'Layout',
  helpLayout: 'Group’s: the direction, gap and alignment of {name}, the same between its layers and its groups. Own: this group’s.',
  groups: 'Group’s',
  own: 'Own',
  stacks: 'Stacks',
  helpStacks: 'Down: each under the one before; Up: each above it; Right or Left: side by side. A layer that shows nothing at the moment (a song layer between songs) takes no room: the rest close up.',
  linedUp: 'Lined up',
  left: 'Left',
  top: 'Top',
  middle: 'Middle',
  right: 'Right',
  bottom: 'Bottom',
  gap: 'Gap',
  gapLabel: 'Gap in pixels',
  sameWidth: 'Same width',
  sameHeight: 'Same height',
  fillWidth: 'Width',
  fillHeight: 'Height',
  fillSame: 'Same',
  fillFit: 'Fit',
  helpFill: 'Every item’s plate as wide as the widest (side by side: as tall as the tallest), so the edges line up; what it shows keeps the alignment. Its groups on the group’s layout do the same.',
  // Look.
  look: 'Look',
  size: 'Size',
  helpSizeInGroup: 'On top of the group’s size.',
  rows: 'Rows',
  oneLine: 'One line',
  opacity: 'Opacity',
  // Background.
  background: 'Background',
  startFrom: 'Start from',
  plate: 'Plate',
  plateLayer: 'A plate behind the text',
  uses: 'Uses',
  helpUses: 'Group’s: the background {name} gives its layers and groups. Own: the one set here.',
  plates: 'Plates',
  aroundAll: 'Around all',
  eachItem: 'Each item',
  helpPlates: 'Around all: one plate behind everything in it; nothing inside draws its own (only text edges). Each item: every layer and group in it that uses the group’s background gets its own plate in this style.',
  on: 'On',
  off: 'Off',
  colour: 'Colour',
  plateColour: 'Plate colour',
  plateOpacity: 'Plate opacity',
  corners: 'Corners',
  cornersLabel: 'Corner radius in pixels',
  padding: 'Padding',
  paddingLabel: 'Padding in pixels',
  border: 'Border',
  borderWidth: 'Border width in pixels',
  borderColour: 'Border colour',
  textEdge: 'Text edge',
  helpEdge: 'Keeps the text readable over a bright game: a thin dark outline all around, or a shadow below and right.',
  none: 'None',
  outline: 'Outline',
  shadow: 'Shadow',
  // A group's layers.
  layers: 'Layers',
  addHere: 'A new layer in this group',
  empty: 'Empty',
  up: 'Up',
  down2: 'Down',
  earlier: 'Earlier',
  later: 'Later',
  moveUp: 'Move {name} up',
  moveDown: 'Move {name} down',
  takeOut: 'Take {name} out of the group',
  takeOutTitle: 'Take it out: it stays on its own where the group is',
  takeOutUpTitle: 'Take it out: it stays in {name}',
  putIn: 'Put a layer into the group',
  putInFirst: 'Put a layer in…',
  allIn: 'Every layer is in it',
  fromGroup: '{name} (from {group})',
  anotherGroup: 'another group',
  groupItem: '{name} (group)',
  moveGroupOut: 'Take {name} out of the group',
  moveGroupOutTitle: 'Take it out: it stays on its own where the group is',
  // Now playing and volume.
  song: 'Song',
  helpSong: 'The title and artist from Windows’ media session: whatever the media keys control, such as Spotify or YouTube Music in a browser. Colours and sizes follow the text style (the title as values, the artist as labels). The Audio page’s Song playing turns reading the song playing on or off.',
  volume: 'Volume',
  helpVolume: 'The system volume of the default output device, and whether it is muted.',
  shows: 'Shows',
  whenShows: 'When it shows',
  onNewSong: 'On a new song',
  whilePlaying: 'While playing',
  onChange: 'On a change',
  allTheTime: 'All the time',
  for: 'For',
  seconds: 'Seconds',
  secondsUnit: 's',
  cover: 'Cover',
  showCover: 'Show the cover',
  helpCover: 'The picture the app gives the media session (an album cover, a video’s thumbnail), left of the title and artist, as tall as they are. Nothing is fetched from the internet; without one the layer shows just the text. The preview shows a grey square where there is none.',
  songOnAudio: 'Song playing on the Audio page',
  sample: 'Windows only: here the preview shows a sample.',
  // Notifications.
  notifications: 'Notifications',
  helpNotifications: 'Alerts are Candela’s own: a pump that stopped, a critical temperature, the countdown to a shutdown. The preview shows made-up ones.',
  alerts: 'Alerts',
  showAlerts: 'Show Candela’s alerts',
  windows: 'Windows',
  fromWindows: 'Notifications from Windows',
  helpWindows: 'Messages, mail and the like from other programs. Windows hides them over full-screen games and with Do Not Disturb on. They can be private, and a recording of the whole screen shows them too.',
  windowsNone: 'Off',
  windowsHidden: 'Only when hidden',
  windowsAll: 'All',
  windowsDenied: 'Windows doesn’t let programs read notifications. In its Settings → Privacy & security → Notifications, turn on notification access.',
  helpSound: 'Heard when Windows hides a message, which then comes without a sound of its own. An alert has the sound chosen with it.',
  windowsOff: 'Notifications are turned off in Windows, so there are none to show. In its Settings → System → Notifications, turn them on, with Do Not Disturb if only Candela should show them.',
  then: 'Then',
  thenLabel: 'After these seconds',
  helpThen: 'What stays of an alert that is still on.',
  thenName: 'Its name stays',
  thenNothing: 'Nothing stays',
  alertsOnMonitor: 'Choose the alerts',
  grave: 'Urgent',
  graveLabel: 'Show urgent alerts at all times',
  helpGrave: 'A fan or pump that stopped, a critical temperature, too much current in a power pin and a countdown to a shutdown show over the game for these seconds also while the display is off or hidden. Not over programs it never shows over.',
});

/**
 * A row of a form: its label (with a "?" for `help`) and its control.
 * @param {string} label @param {HTMLElement} control @param {string} [help]
 */
export function row(label, control, help) {
  const isField = control instanceof HTMLInputElement || control instanceof HTMLSelectElement;
  let lab;
  if (isField) {
    if (!control.id) control.id = uid('f');
    lab = h('div', { class: 'lab' }, h('label', { for: control.id }, label), help ? h('cd-help', { label: t('about', { name: label }), text: help }) : null);
  } else {
    lab = h('div', { class: 'lab' }, h('span', {}, label), help ? h('cd-help', { label: t('about', { name: label }), text: help }) : null);
    if (!control.getAttribute('aria-label')) {
      if (!control.getAttribute('role')) control.setAttribute('role', 'group');
      control.setAttribute('aria-label', label);
    }
  }
  return [lab, h('div', { class: 'ctl' }, control)];
}

/**
 * A section: its heading (with a "?" for `help`), tools at its end, and its body.
 * @param {string} id @param {string} title @param {{ help?: string, tools?: any[], body: any[] }} o
 */
export function section(id, title, { help, tools = [], body }) {
  return h('section', { class: 'osdp-sec', dataset: { sec: id } },
    h('div', { class: 'osdp-sec-head' }, h('h3', { tabindex: '-1' }, title), help ? h('cd-help', { label: t('about', { name: title }), text: help }) : null,
      tools.length ? h('span', { class: 'osdp-sec-tools' }, ...tools) : null),
    ...body);
}

/** A number with its unit after it. @param {HTMLElement} input @param {string} unit */
const withUnit = (input, unit) => h('span', { class: 'inline osds-unit' }, input, h('span', { class: 'muted' }, unit));

/**
 * The inspector. `ctx` is the page's.
 * @param {any} ctx
 */
export function createInspector(ctx) {
  const el = h('section', { class: 'osdp-inspector osds-insp', 'aria-label': t('inspector') });
  /** Items whose style editor is open, by layer id and index. */
  const open = new Set();

  function render({ force = false } = {}) {
    const l = ctx.layer();
    const g = ctx.group();
    const d = ctx.data();
    const layers = ctx.layers();
    const groups = ctx.groups();
    const key = JSON.stringify([ctx.selected(), l, g, groups, (l || g) && layers.map((x) => [x.id, x.name, x.enabled, x.group, x.kind]),
      ctx.style(), ctx.catalog().map((x) => x.id), [...open], d?.monitors, d?.supported, d?.media_supported, d?.volume_supported, l?.kind === 'notifications' && d?.windows_notifications, knownGames().length, layers.length, groups.length]);
    if (!force && el.dataset.key === key) return;
    if (!force && el.contains(document.activeElement)) return;
    el.dataset.key = key;
    const was = /** @type {HTMLElement | null} */ (el.querySelector('.osds-insp-body'));
    const top = was && was.dataset.for === ctx.selected() ? was.scrollTop : 0;
    keepFocus(el, () => fill(el, ...(g ? groupParts(g) : l ? layerParts(l) : addParts())));
    const now = /** @type {HTMLElement | null} */ (el.querySelector('.osds-insp-body'));
    if (now) { now.dataset.for = ctx.selected(); now.scrollTop = top; }
  }
  /** Saves with `put` and then draws the inspector again, also with the focus in it (the change shows or hides fields). */
  const reshape = (put) => Promise.resolve(put()).then(() => render({ force: true }));

  /** The head, the jump links to the sections, and the sections that scroll under them. */
  function parts(headEl, sections) {
    const bodyEl = h('div', { class: 'osds-insp-body' }, ...sections);
    const secs = sections.filter((x) => x instanceof HTMLElement && x.classList.contains('osdp-sec'));
    const nav = h('nav', { class: 'osds-insp-nav', 'aria-label': t('sections') },
      ...secs.map((sec) => h('button', { type: 'button', dataset: { to: sec.dataset.sec }, onclick: () => scrollToSection(sec.dataset.sec, { focus: true }) }, sec.querySelector('h3')?.textContent || '')));
    return [headEl, nav, bodyEl];
  }
  /**
   * Scrolls the inspector to a section (`items`, `shows`, `place`, `look`, `background`, `layers`, …);
   * with `focus` the keyboard goes along to its heading, so the next Tab is in the section.
   * @param {string} id @param {{ focus?: boolean }} [o]
   */
  function scrollToSection(id, { focus = false } = {}) {
    const bodyEl = /** @type {HTMLElement | null} */ (el.querySelector('.osds-insp-body'));
    const sec = /** @type {HTMLElement | null} */ (el.querySelector(`.osdp-sec[data-sec="${id}"]`));
    if (!bodyEl || !sec) return;
    bodyEl.scrollTo({ top: sec.offsetTop - bodyEl.offsetTop, behavior: reducedMotion() ? 'auto' : 'smooth' });
    if (focus) /** @type {HTMLElement | null} */ (sec.querySelector('h3'))?.focus({ preventScroll: true });
  }
  function head(kindIcon, nameInput, kindText, del) {
    return h('div', { class: 'osds-insp-head' }, h('span', { class: 'osdp-kind' }, icon(kindIcon)), nameInput, h('span', { class: 'chip-sm' }, kindText), del);
  }
  function nameField(value, placeholder, label, onSave) {
    const input = h('input', { type: 'text', value: value || '', maxlength: 32, placeholder, 'aria-label': label, class: 'osdp-name osds-name', spellcheck: 'false', autocomplete: 'off' });
    input.addEventListener('change', () => onSave(input.value.trim()));
    input.addEventListener('keydown', (e) => { if (e.key === 'Enter') input.blur(); else if (e.key === 'Escape') { input.value = value || ''; input.blur(); } });
    return input;
  }

  /* Nothing selected: what can be added. */

  function addParts() {
    return [
      h('div', { class: 'osds-insp-head' }, h('h2', {}, t('add'))),
      h('div', { class: 'osds-insp-body osds-addlist', role: 'list', 'aria-label': t('addList') },
        ...ctx.addChoices().map((c) => h('div', { role: 'listitem' }, h('button', {
          type: 'button', class: 'osds-addrow', disabled: c.disabled, title: c.detail, dataset: { kind: c.kind },
          onclick: () => (c.kind === 'group' ? ctx.addGroup('', c.into) : ctx.addLayer(c.kind, c.into)),
        }, h('span', { class: 'osdp-kind' }, icon(c.icon)), h('span', { class: 'osds-addrow-name' }, c.label), icon('plus'))))),
    ];
  }

  /* A layer */

  function layerParts(l) {
    const name = layerName(l);
    const nameInput = nameField(l.name && layerName(l), kindName(l.kind), t('nameLayer'), (v) => ctx.saveLayer((x) => { x.name = v; return x; }));
    const del = iconBtn('trash', t('remove', { name }), () => ctx.removeLayer(l), { class: 'danger', title: t('removeLayerTitle') });
    const g = groupOf(ctx.settings(), l);
    const sections = [];
    if (l.kind === 'metrics') sections.push(itemsSection(ctx, l, open, () => render({ force: true })));
    else if (l.kind === 'now_playing') sections.push(nowPlayingSection(l));
    else if (l.kind === 'volume') sections.push(volumeSection(l));
    else if (l.kind === 'notifications') sections.push(notificationsSection(l));
    else sections.push(note(t('newerNote'), '', 'info'));
    sections.push(whenSection(l, (change) => ctx.saveLayer(change)));
    sections.push(placeSection(l, (change) => ctx.saveLayer(change), { group: groupChoice(l, g), inGroup: !!g }));
    const follow = g ? {
      value: l.background_from === 'group' ? 'group' : 'own', name: g.name || g.id,
      onChange: (v) => reshape(() => ctx.saveLayer((x) => { x.background_from = v; return x; })),
    } : null;
    sections.push(lookSection(l, (change) => ctx.saveLayer(change), { inGroup: !!g }),
      backgroundSection(backgroundOf(l), (b) => ctx.saveLayer((x) => { x.background = b; delete x.plate; return x; }), { follow }));
    return parts(head(KIND_ICON[l.kind] || 'layers', nameInput, l.kind in KIND_ICON ? kindName(l.kind) : t('newer'), del), sections);
  }

  /** Every group a layer can go into: each main group, its sub-groups under it ("Left › Game 1"). */
  function groupOptions() {
    const settings = ctx.settings();
    const mains = ctx.groups().filter((x) => !parentOf(settings, x));
    return mains.flatMap((m) => [{ value: m.id, label: m.name || m.id },
      ...subgroupsOf(settings, m).map((x) => ({ value: x.id, label: t('subIn', { group: m.name || m.id, name: x.name || x.id }) }))]);
  }

  /** A layer's group: on its own, one of the groups, or a new one around it; and a way to the group. */
  function groupChoice(l, g) {
    const NEW = '\u0000new';
    const groupSel = selectInput({
      label: t('group'), value: g ? g.id : '',
      options: [{ value: '', label: t('onItsOwn') }, ...groupOptions(), { value: NEW, label: t('newGroup') }],
      onChange: (v) => {
        if (v === NEW) ctx.addGroup(l.id);
        else ctx.moveToGroup(l.id, v, { alone: true });
      },
    });
    const edit = g ? iconBtn('external', t('editGroup', { name: g.name || g.id }), () => ctx.select(groupKey(g.id))) : null;
    return row(t('group'), h('div', { class: 'inline osds-grouprow' }, groupSel, edit));
  }

  /* A group */

  function groupParts(g) {
    const name = g.name || t('group');
    const parent = parentOf(ctx.settings(), g);
    const nameInput = nameField(g.name, t('group'), t('nameGroup'), (v) => ctx.saveGroup((x) => { x.name = v; return x; }));
    const del = iconBtn('trash', t('remove', { name }), () => ctx.removeGroup(g), { class: 'danger', title: t('removeGroupTitle') });
    const saveG = (change) => ctx.saveGroup(change);
    const plates = { value: g.plates === 'each' ? 'each' : 'shared', onChange: (v) => reshape(() => ctx.saveGroup((x) => { x.plates = v; return x; })) };
    const follow = parent ? {
      value: g.background_from === 'own' ? 'own' : 'group', name: parent.name || parent.id,
      onChange: (v) => reshape(() => ctx.saveGroup((x) => { x.background_from = v; return x; })),
    } : null;
    return parts(head('folder', nameInput, parent ? t('subgroup') : t('group'), del), [
      membersSection(g),
      whenSection(g, saveG, { group: true }),
      parent
        ? placeSection(g, saveG, { inGroup: true, group: [...parentChoice(g, parent), ...arrangeRows(g, parent)] })
        : placeSection(g, saveG, { group: subgroupsOf(ctx.settings(), g).length ? [] : parentChoice(g, null), arrange: arrangeRows(g) }),
      lookSection(g, saveG, { inGroup: !!parent }),
      backgroundSection(g.background, (b) => ctx.saveGroup((x) => { x.background = b; return x; }), { group: true, follow, plates })]);
  }

  /** A group's main group: on its own, or one of the main groups (a group holding groups has none). */
  function parentChoice(g, parent) {
    const settings = ctx.settings();
    const mains = ctx.groups().filter((x) => x.id !== g.id && !parentOf(settings, x));
    if (!parent && !mains.length) return [];
    const sel = selectInput({
      label: t('group'), value: parent ? parent.id : '',
      options: [{ value: '', label: t('onItsOwn') }, ...mains.map((x) => ({ value: x.id, label: x.name || x.id }))],
      onChange: (v) => ctx.moveGroupTo(g.id, v),
    });
    const edit = parent ? iconBtn('external', t('editGroup', { name: parent.name || parent.id }), () => ctx.select(groupKey(parent.id))) : null;
    return row(t('group'), h('div', { class: 'inline osds-grouprow' }, sel, edit));
  }

  /** A group's items in order (its layers; a main group's sub-groups among them): move them up and down, take one out, put one in, add one. */
  function membersSection(g) {
    const settings = ctx.settings();
    const parent = parentOf(settings, g);
    const items = groupItems(settings, g);
    const dir = parent && g.arrange_from !== 'own' ? parent.direction : g.direction;
    const across = dir === 'right' || dir === 'left';
    const ol = h('ol', { class: 'osdp-members' });
    items.forEach((it, k) => {
      const x = it.item;
      const isGroup = it.kind === 'group';
      const key = isGroup ? groupKey(x.id) : x.id;
      const lname = isGroup ? x.name || t('group') : layerName(x);
      // An empty group has no place among the layers yet: it comes last.
      const fixed = isGroup && !it.members.length;
      const li = h('li', { class: ['osdp-member', isGroup && 'group', (isGroup ? x.enabled === false : !x.enabled) && 'off'], dataset: { id: key } },
        h('span', { class: 'osdp-kind' }, icon(isGroup ? 'folder' : KIND_ICON[x.kind] || 'layers')),
        h('button', { type: 'button', class: 'link osdp-member-name', onclick: () => ctx.select(key) }, lname),
        h('span', { class: 'osdp-item-tools' },
          iconBtn('up', t('moveUp', { name: lname }), () => ctx.moveInGroup(g.id, key, -1), { disabled: k === 0 || fixed, title: across ? t('earlier') : t('up') }),
          iconBtn('down', t('moveDown', { name: lname }), () => ctx.moveInGroup(g.id, key, 1), { disabled: k === items.length - 1 || fixed || (items[k + 1]?.kind === 'group' && !items[k + 1].members.length), title: across ? t('later') : t('down2') }),
          isGroup
            ? iconBtn('detach', t('moveGroupOut', { name: lname }), () => ctx.moveGroupTo(x.id, ''), { title: t('moveGroupOutTitle') })
            : iconBtn('detach', t('takeOut', { name: lname }), () => ctx.moveToGroup(x.id, ''), { title: parent ? t('takeOutUpTitle', { name: parent.name || parent.id }) : t('takeOutTitle') })));
      setActions(li, ctx.menuOf(key));
      ol.append(li);
    });
    if (!items.length) ol.append(h('li', { class: 'osdp-member muted' }, t('empty')));
    const free = ctx.layers().filter((l) => l.group !== g.id);
    // A main group takes other main groups that hold no groups themselves.
    const freeGroups = parent ? [] : ctx.groups().filter((x) => x.id !== g.id && !parentOf(settings, x) && !subgroupsOf(settings, x).length);
    const groupName = (id) => ctx.groups().find((x) => x.id === id)?.name || t('anotherGroup');
    const putIn = selectInput({
      label: t('putIn'), value: '', cls: 'osds-putin',
      options: [{ value: '', label: free.length || freeGroups.length ? t('putInFirst') : t('allIn') },
        ...free.map((l) => {
          const lname = layerName(l);
          return { value: l.id, label: l.group ? t('fromGroup', { name: lname, group: groupName(l.group) }) : lname };
        }),
        ...freeGroups.map((x) => ({ value: groupKey(x.id), label: t('groupItem', { name: x.name || x.id }) }))],
      onChange: (id) => {
        if (!id) return;
        const sub = id.startsWith('group:') ? id.slice(6) : null;
        if (sub !== null) ctx.moveGroupTo(sub, g.id); else ctx.moveToGroup(id, g.id);
      },
    });
    putIn.disabled = !free.length && !freeGroups.length;
    const addHere = btn(t('add'), (e) => ctx.addMenu(/** @type {HTMLElement} */ (e.currentTarget), g.id), { sm: true, icon: 'plus', title: t('addHere') });
    addHere.setAttribute('aria-haspopup', 'menu');
    return section('layers', t('layers'), { tools: [addHere], body: [ol, putIn] });
  }

  /**
   * How a group's items follow one another: rows for its Place section. A
   * sub-group: its main group's (`parent`) or its own.
   */
  function arrangeRows(g, parent = null) {
    const follows = !!parent && g.arrange_from !== 'own';
    const choice = parent ? row(t('layout'), segmented({
      label: t('layout'), value: follows ? 'group' : 'own', cls: 'compact osds-fill',
      options: [{ value: 'group', label: t('groups') }, { value: 'own', label: t('own') }],
      onChange: (v) => reshape(() => ctx.saveGroup((x) => {
        x.arrange_from = v;
        // Own starts from what it had: the main group's.
        if (v === 'own' && follows) Object.assign(x, { direction: parent.direction, gap: parent.gap, align: parent.align, fill: parent.fill === true });
        return x;
      })),
    }), t('helpLayout', { name: parent.name || parent.id })) : [];
    if (follows) return choice;
    const across = g.direction === 'right' || g.direction === 'left';
    const dir = segmented({
      label: t('stacks'), value: g.direction || 'down', cls: 'compact osds-fill',
      options: DIRECTIONS.map(([value]) => ({ value, label: directionName(value), title: directionTitle(value) })),
      onChange: (v) => reshape(() => ctx.saveGroup((x) => { x.direction = v; return x; })),
    });
    const align = segmented({
      label: t('linedUp'), value: g.align || 'start', cls: 'compact osds-fill',
      options: ALIGNS.map((value) => ({ value, label: { start: across ? t('top') : t('left'), middle: t('middle'), end: across ? t('bottom') : t('right') }[value] })),
      onChange: (v) => ctx.saveGroup((x) => { x.align = v; return x; }),
    });
    const max = ctx.data()?.limits?.gap ?? 64;
    const gap = numberInput({ value: g.gap ?? 6, min: 0, max, step: 1, int: true, label: t('gapLabel'), width: '64px', onChange: (v) => ctx.saveGroup((x) => { x.gap = v; return x; }) });
    // Only where items have plates of their own: inside one plate around all it shows nothing.
    const fillRow = groupLook(ctx.settings(), g).shared ? [] : (() => {
      const name = across ? t('sameHeight') : t('sameWidth');
      const word = (on) => (on ? t('fillSame') : t('fillFit'));
      const state = h('span', { class: 'muted' }, word(!!g.fill));
      const sw = switchInput({ checked: !!g.fill, label: name, onChange: (on) => { state.textContent = word(on); ctx.saveGroup((x) => { x.fill = on; return x; }); } });
      return row(across ? t('fillHeight') : t('fillWidth'), h('label', { class: 'switch-row' }, sw, state), t('helpFill'));
    })();
    return [...choice, ...row(t('stacks'), dir, t('helpStacks')), ...row(t('linedUp'), align), ...row(t('gap'), withUnit(gap, 'px')), ...fillRow];
  }

  /* Which programs a group or a layer shows over */

  function whenSection(item, saveItem, { group: isGroup = false } = {}) {
    // What it follows: a layer its group, a sub-group its main group.
    const g = isGroup ? parentOf(ctx.settings(), item) : groupOf(ctx.settings(), item);
    const when = item.when || (isGroup ? 'always' : 'group');
    const options = [
      ...(isGroup && !g ? [] : [{ value: 'group', label: g ? t('likeGroup') : t('always') }]),
      ...(isGroup || g ? [{ value: 'always', label: t('always') }] : []),
      { value: 'games', label: t('inGames') },
      { value: 'only', label: t('onlyIn') },
      { value: 'except', label: t('allBut') },
    ];
    const seg = selectInput({
      label: t('over'), value: !isGroup && !g && when === 'always' ? 'group' : when, options, settle: null,
      onChange: (v) => reshape(() => saveItem((x) => { x.when = v; return x; })),
    });
    const list = Array.isArray(item.programs) ? item.programs : [];
    const choose = btn(list.length ? t('changeGames') : t('chooseGames'), async () => {
      const next = await pickPrograms({
        title: t('gamesFor', { name: item.name || (isGroup ? t('theGroup') : t('theLayer')) }),
        intro: when === 'except' ? t('pickExcept') : t('pickOnly'),
        chosen: list,
      });
      if (next) reshape(() => saveItem((x) => { x.programs = next; if (x.when === 'group' || x.when === 'always' || !x.when) x.when = 'only'; return x; }));
    }, { sm: true, icon: 'games' });
    const listed = when === 'only' || when === 'except';
    const chips = programChips(list, (p) => reshape(() => saveItem((x) => { x.programs = (x.programs || []).filter((q) => !hasProgram([q], p)); return x; })), listed ? t('noGame') : '');
    const ruleText = () => { const r = groupRule(ctx.settings(), g); return whenText(r.when, r.programs, knownGames()).replace(/^./, (c) => c.toLowerCase()); };
    const help = isGroup ? (g ? t('helpSubWhen', { name: g.name || g.id, when: ruleText() }) : t('helpGroupWhen'))
      : g ? t('helpInGroup', { name: g.name || g.id, when: ruleText() }) : t('helpOwnWhen');
    return section('shows', t('showsIn'), {
      help: `${help} ${t('helpInGames')}`,
      body: [h('div', { class: 'form' }, ...row(t('over'), seg),
        ...(listed || (list.length && when !== 'games') ? row(when === 'except' ? t('notIn') : t('games'), h('div', { class: 'stack osds-games' }, chips, h('div', {}, choose))) : []))],
    });
  }

  /* The background of a layer or a whole group */

  /**
   * `follow`: in a group, whether it uses the group's background or its own;
   * `plates`: a group's one plate around all or one per item.
   */
  function backgroundSection(bg, put, { group: isGroup = false, follow = null, plates = null } = {}) {
    const uses = follow ? row(t('uses'), segmented({
      label: t('uses'), value: follow.value, cls: 'compact osds-fill',
      options: [{ value: 'group', label: t('groups') }, { value: 'own', label: t('own') }],
      onChange: (v) => follow.onChange(v),
    }), t('helpUses', { name: follow.name })) : [];
    if (follow?.value === 'group') return section('background', t('background'), { body: [h('div', { class: 'form' }, ...uses)] });
    const b = isObj(bg) ? { ...BACKGROUNDS.plate, ...bg } : { ...(isGroup ? BACKGROUNDS.none : BACKGROUNDS.plate) };
    const set = (patch) => put({ ...b, ...patch });
    const setSoon = debounce(set, 300);
    const preset = presetOf(b);
    const presets = h('div', { class: 'osdp-presets', role: 'group', 'aria-label': t('startFrom') },
      ...BACKGROUND_PRESETS.map(([k]) => h('button', {
        type: 'button', class: ['btn', 'sm', 'ghost', preset === k && 'on'], 'aria-pressed': String(preset === k), dataset: { preset: k },
        onclick: () => reshape(() => put({ ...BACKGROUNDS[k] })),
      }, h('span', { class: ['osdp-swatch', `bg-${k}`], 'aria-hidden': 'true' }), h('span', {}, presetName(k)))));
    const plateState = h('span', { class: 'muted' }, b.plate ? t('on') : t('off'));
    const plate = switchInput({
      checked: !!b.plate, label: t('plateLayer'),
      onChange: (on) => {
        plateState.textContent = on ? t('on') : t('off');
        reshape(() => set(on ? { plate: true, padding: Math.max(b.padding, 6), edge: 'none' } : { plate: false, padding: 2, edge: 'outline' }));
      },
    });
    const platesSeg = plates ? segmented({
      label: t('plates'), value: plates.value, cls: 'compact osds-fill',
      options: [{ value: 'shared', label: t('aroundAll') }, { value: 'each', label: t('eachItem') }],
      onChange: (v) => plates.onChange(v),
    }) : null;
    const color = colorField(b.color || '#111214', (v) => setSoon({ color: v }), { label: t('plateColour') });
    const opacity = fader({ value: b.opacity ?? 0.78, min: 0, max: 1, step: 0.01, percent: true, label: t('plateOpacity'), onInput: (v) => setSoon({ opacity: Math.round(v * 100) / 100 }), onCommit: () => setSoon.flush() });
    const radius = numberInput({ value: b.radius ?? 6, min: 0, max: 24, step: 1, int: true, label: t('cornersLabel'), width: '64px', onChange: (v) => set({ radius: v }) });
    const padding = numberInput({ value: b.padding ?? 8, min: 0, max: 32, step: 1, int: true, label: t('paddingLabel'), width: '64px', onChange: (v) => set({ padding: v }) });
    const borderW = numberInput({ value: b.border_width ?? 0, min: 0, max: 4, step: 0.5, label: t('borderWidth'), width: '64px', onChange: (v) => set({ border_width: v }) });
    const borderC = colorField(b.border_color || '#ffffff', (v) => setSoon({ border_color: v }), { label: t('borderColour'), compact: true });
    const edge = segmented({
      label: t('textEdge'), value: b.edge || 'none', cls: 'compact osds-fill',
      options: [{ value: 'none', label: t('none') }, { value: 'outline', label: t('outline') }, { value: 'shadow', label: t('shadow') }],
      onChange: (v) => set({ edge: v }),
    });
    return section('background', t('background'), {
      body: [h('div', { class: 'form' },
        ...uses,
        ...(platesSeg ? row(t('plates'), platesSeg, t('helpPlates')) : []),
        ...row(t('startFrom'), presets),
        ...row(t('plate'), h('label', { class: 'switch-row' }, plate, plateState)),
        ...(b.plate ? [...row(t('colour'), color), ...row(t('opacity'), opacity.el), ...row(t('corners'), withUnit(radius, 'px'))] : []),
        ...row(t('padding'), withUnit(padding, 'px')),
        ...row(t('border'), h('span', { class: 'inline osds-unit' }, borderW, h('span', { class: 'muted' }, 'px'), borderC)),
        ...row(t('textEdge'), edge, t('helpEdge')))],
    });
  }

  /* Now playing and volume */

  function onChangeSection(l, { id, what, always, change, help, extra = [] }) {
    // A list, not side-by-side choices: the two longer phrases fit any language in the narrow column.
    const show = selectInput({
      label: t('whenShows'), value: l.show === 'always' ? 'always' : 'on_change', cls: 'osds-wide',
      options: [{ value: 'on_change', label: change }, { value: 'always', label: always }],
      onChange: (v) => reshape(() => ctx.saveLayer((x) => { x.show = v; return x; })),
    });
    const secs = numberInput({ value: l.seconds ?? 6, min: 1, max: 30, step: 1, int: true, label: t('seconds'), width: '64px', onChange: (v) => ctx.saveLayer((x) => { x.seconds = v; return x; }) });
    secs.disabled = l.show === 'always';
    return section(id, what, { help, body: [h('div', { class: 'form' }, ...row(t('shows'), show), ...row(t('for'), withUnit(secs, t('secondsUnit'))), ...extra)] });
  }
  function nowPlayingSection(l) {
    const coverState = h('span', { class: 'muted' }, l.cover === false ? t('off') : t('on'));
    const cover = switchInput({
      checked: l.cover !== false, label: t('showCover'),
      onChange: (on) => { coverState.textContent = on ? t('on') : t('off'); ctx.saveLayer((x) => { x.cover = on; return x; }); },
    });
    const sample = ctx.data()?.media_supported === false ? h('cd-help', { label: t('about', { name: t('song') }), text: t('sample') }) : null;
    const sec = onChangeSection(l, {
      id: 'song', what: t('song'), change: t('onNewSong'), always: t('whilePlaying'), help: t('helpSong'),
      extra: row(t('cover'), h('label', { class: 'switch-row' }, cover, coverState), t('helpCover')),
    });
    sec.append(h('p', { class: 'osds-link' }, h('a', { href: '#/audio/lighting/sound-now-playing' }, t('songOnAudio')), sample));
    return sec;
  }
  function volumeSection(l) {
    return onChangeSection(l, { id: 'volume', what: t('volume'), change: t('onChange'), always: t('allTheTime'), help: ctx.data()?.volume_supported === false ? `${t('helpVolume')} ${t('sample')}` : t('helpVolume') });
  }

  /* Notifications */

  /** The sound of a message Windows hides. */
  function soundField(l) {
    const field = /** @type {import('../../editors/sound-field.js').CdSoundField} */ (h('cd-sound-field', { class: 'full' }));
    field.value = l.sound ?? NONE;
    field.volume = l.sound_volume ?? VOLUME;
    field.help = t('helpSound');
    field.addEventListener('change', (e) => {
      // A deleted sound is gone from the other layers that had it, too.
      const { deleted } = /** @type {CustomEvent} */ (e).detail;
      ctx.save({
        layers: ctx.layers().map((x) => (x.id === l.id ? { ...x, sound: field.value, sound_volume: field.volume }
          : deleted && x.sound === deleted ? { ...x, sound: NONE } : x)),
      });
    });
    return field;
  }

  function notificationsSection(l) {
    const alertsState = h('span', { class: 'muted' }, l.alerts === false ? t('off') : t('on'));
    const alerts = switchInput({
      checked: l.alerts !== false, label: t('showAlerts'),
      onChange: (on) => reshape(() => ctx.saveLayer((x) => { x.alerts = on; return x; })),
    });
    const windows = selectInput({
      label: t('fromWindows'), value: l.windows ?? 'none', cls: 'osds-wide',
      options: [{ value: 'none', label: t('windowsNone') }, { value: 'held_back', label: t('windowsHidden') }, { value: 'all', label: t('windowsAll') }],
      onChange: (v) => reshape(() => ctx.saveLayer((x) => { x.windows = v; return x; })),
    });
    const secs = numberInput({ value: l.seconds ?? 8, min: 1, max: 30, step: 1, int: true, label: t('seconds'), width: '64px', onChange: (v) => ctx.saveLayer((x) => { x.seconds = v; return x; }) });
    const then = selectInput({
      label: t('thenLabel'), value: l.show === 'on_change' ? 'on_change' : 'always', cls: 'osds-wide',
      options: [{ value: 'always', label: t('thenName') }, { value: 'on_change', label: t('thenNothing') }],
      onChange: (v) => ctx.saveLayer((x) => { x.show = v; return x; }),
    });
    const graveOn = ctx.settings()?.grave_alerts !== false;
    const graveState = h('span', { class: 'muted' }, graveOn ? t('on') : t('off'));
    const grave = switchInput({
      checked: graveOn, label: t('graveLabel'),
      onChange: (on) => { graveState.textContent = on ? t('on') : t('off'); ctx.save({ grave_alerts: on }); },
    });
    const state = ctx.data()?.windows_notifications;
    const seen = (l.windows ?? 'none') === 'none' ? null : state?.denied ? t('windowsDenied') : state?.off ? t('windowsOff') : state?.problem;
    return section('notifications', t('notifications'), {
      help: state?.supported === false ? t('sample') : t('helpNotifications'),
      body: [
        h('div', { class: 'form' },
          ...row(t('alerts'), h('label', { class: 'switch-row' }, alerts, alertsState)),
          ...row(t('windows'), windows, t('helpWindows')),
          (l.windows ?? 'none') === 'none' ? null : soundField(l),
          ...row(t('for'), withUnit(secs, t('secondsUnit'))),
          ...(l.alerts === false ? [] : row(t('then'), then, t('helpThen'))),
          ...row(t('grave'), h('label', { class: 'switch-row' }, grave, graveState), t('helpGrave'))),
        seen ? note(seen, 'warn') : null,
        h('p', { class: 'osds-link' }, h('a', { href: '#/monitor/alerts' }, t('alertsOnMonitor'))),
      ].filter(Boolean),
    });
  }

  /* Place and look */

  function placeSection(l, saveItem, { group = null, inGroup = false, arrange = [] } = {}) {
    if (inGroup) return section('place', t('place'), { body: [h('div', { class: 'form' }, ...group)] });
    const name = uid('anchor');
    const anchorText = h('span', { class: 'muted osdp-anchor-text' }, anchorName(l.anchor));
    const grid = h('div', { class: 'osdp-anchors', role: 'radiogroup', 'aria-label': t('point') },
      ...ANCHORS.map(([value]) => {
        const input = h('input', { type: 'radio', name, value, checked: value === (l.anchor || 'top_left'), 'aria-label': anchorName(value) });
        input.addEventListener('change', () => {
          if (!input.checked) return;
          anchorText.textContent = anchorName(value);
          saveItem((x) => { x.offset = offsetFor(x.anchor || 'top_left', value, x.offset); x.anchor = value; return x; });
        });
        return h('label', { class: `osdp-anchor a-${value}`, title: anchorName(value) }, input);
      }));
    const lim = ctx.data()?.limits?.offset ?? 4000;
    const [ox, oy] = Array.isArray(l.offset) ? l.offset : [0, 0];
    const offX = numberInput({ value: ox, min: -lim, max: lim, step: 1, int: true, label: t('across'), width: '64px', cls: 'osdp-off-x', onChange: (v) => saveItem((x) => { x.offset = [v, x.offset?.[1] ?? 0]; return x; }) });
    const offY = numberInput({ value: oy, min: -lim, max: lim, step: 1, int: true, label: t('down'), width: '64px', cls: 'osdp-off-y', onChange: (v) => saveItem((x) => { x.offset = [x.offset?.[0] ?? 0, v]; return x; }) });
    const mons = Array.isArray(ctx.data()?.monitors) ? ctx.data().monitors : [];
    const options = [
      { value: 'foreground', label: t('gameMonitor') },
      { value: 'primary', label: t('primary') },
      ...mons.map((m) => ({ value: m.id, label: t(m.primary ? 'monitorPrimary' : 'monitorName', { name: screenName(m.name || m.id), width: m.width, height: m.height }) })),
    ];
    const chosen = monitorOf(l.monitor, mons)?.id || l.monitor || 'foreground';
    if (!options.some((o) => o.value === chosen)) options.push({ value: chosen, label: t('notConnected', { id: monitorWord(chosen) }) });
    const monitor = selectInput({ label: t('monitor'), options, value: chosen, cls: 'osds-wide', onChange: (v) => saveItem((x) => { x.monitor = v; return x; }) });
    return section('place', t('place'), {
      help: t('helpPlace'),
      body: [h('div', { class: 'form' },
        ...(group || []),
        ...row(t('from'), h('div', { class: 'inline osdp-anchor-row' }, grid, anchorText)),
        ...row(t('distance'), h('div', { class: 'inline osdp-offset' },
          h('label', { class: 'inline' }, h('span', { class: 'muted' }, 'X'), offX), // i18n-ignore
          h('label', { class: 'inline' }, h('span', { class: 'muted' }, 'Y'), offY), // i18n-ignore
          h('span', { class: 'muted' }, 'px')), t('helpDistance')),
        ...row(t('monitor'), monitor),
        ...arrange)],
    });
  }
  /** Brings the place fields in line after the arrow keys moved the layer. */
  function syncPlace() {
    const l = ctx.placed(ctx.selectedKey());
    if (!l) return;
    const x = /** @type {HTMLInputElement | null} */ (el.querySelector('.osdp-off-x'));
    const y = /** @type {HTMLInputElement | null} */ (el.querySelector('.osdp-off-y'));
    if (x && document.activeElement !== x) x.value = String(l.offset?.[0] ?? 0);
    if (y && document.activeElement !== y) y.value = String(l.offset?.[1] ?? 0);
  }

  function lookSection(l, saveItem, { inGroup = false } = {}) {
    const saveScale = debounce((v) => saveItem((x) => { x.scale = Math.round(v * 100) / 100; return x; }), 350);
    const saveOpacity = debounce((v) => saveItem((x) => { x.opacity = Math.round(v * 100) / 100; return x; }), 350);
    const scale = fader({ value: l.scale ?? 1, min: 0.5, max: 3, step: 0.05, percent: true, label: t('size'), onInput: (v) => saveScale(v), onCommit: () => saveScale.flush() });
    const opacity = fader({ value: l.opacity ?? 1, min: 0.2, max: 1, step: 0.05, percent: true, label: t('opacity'), onInput: (v) => saveOpacity(v), onCommit: () => saveOpacity.flush() });
    // A metrics layer: its rows one under the other, or side by side in one line.
    const lines = l.kind !== 'metrics' ? [] : row(t('layout'), segmented({
      label: t('layout'), value: l.line ? 'line' : 'rows', cls: 'compact osds-fill',
      options: [{ value: 'rows', label: t('rows') }, { value: 'line', label: t('oneLine') }],
      onChange: (v) => saveItem((x) => { x.line = v === 'line'; return x; }),
    }));
    return section('look', t('look'), { body: [h('div', { class: 'form' }, ...lines, ...row(t('size'), scale.el, inGroup ? t('helpSizeInGroup') : undefined), ...row(t('opacity'), opacity.el))] });
  }

  /** Puts the focus in the name field (the menus' Rename). */
  function focusName() {
    const input = /** @type {HTMLInputElement | null} */ (el.querySelector('.osds-name'));
    input?.focus();
    input?.select();
  }

  return { el, render, syncPlace, scrollToSection, focusName, open };
}
