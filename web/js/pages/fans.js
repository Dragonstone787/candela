// Cooling (`#/cooling`, docs/develop/website.md, "The pages"), and a device's Fans tab:
// fan and pump channels, presets, shared curves and the safety override. This
// is the one place where fans are set: each channel's mode, and what the
// running profile sets over it (a profile's page shows what it sets and links
// here). One word per level: the cooling profile's "Custom" (the channels
// differ), a channel's "Mode", and "While profile … runs" in its Advanced part. Two devices of one model are numbered ("#1", "#2"), as on
// every page.
//
// The page has two tabs in its header, each with its address, under a strip
// with the cooling profile, the temperatures the fans answer to and Safety:
// - Fans and pumps (`#/cooling`): the board, a row per channel grouped by
//   device (<cd-channel-row>: speed, duty, the last minutes, the mode as a
//   select changed in place, what it runs on). A row opens in place, one at a
//   time (`#/cooling/<device>/<channel>`; `#/cooling/<device>` opens the
//   device's first): one graph of speed and the temperature it follows, then
//   its settings (a line while the running profile sets the channel, presets,
//   the curve drawn large with the live point, Advanced), the h() code of
//   channelDetail(), which the element mounts.
// - Curves (`#/cooling/curves`, `#/cooling/curves/<id>`, `…/new`): the shared
//   curves beside the one open, with the fans and pumps that follow each.
// Safety (`#/cooling/safety`, or the strip's button) is a dialog over the
// board: the critical-temperature override, as settings rows. "Test fans…" in
// the header, and "Test…" in a channel's Advanced, open the fan test run's
// (fan-test.js).
// A device's Fans tab shows the same board for that device alone, without the
// strip (<cd-cooling-fans device=…>, fanControlView()).
//
// Its layout is in css/kit/fans.css, beside <cd-channel-row>: a sheet of its
// own (css/pages/cooling.css) needs a line in the service's list of files.

import { clamp, clone, debounce, enc, isObj, num, r2, uid } from '../lib/util.js';
import { deviceError } from '../lib/devices.js';
import { fmtValue, humanize, numberSame } from '../lib/format.js';
import { formatDate, formatList, messages } from '../lib/i18n.js';
import { gpuSaid } from '../lib/gpu-words.js';
import { channelName, sensorName, sourceName } from '../lib/reading-names.js';
import { curveFn } from '../lib/curve.js';
import {
  CURVE_LIMITS, PROFILE_NAMES, absentFollowers, coolingProfile, dutyAt, followedCurves, followerKey, followerNames, followersOf, keySensors, leadingCurve, measuredOf,
  exitOf, modeCounts, modePatch, newSkip, presetWords, roundRpm, rpmAt,
} from '../lib/fans.js';
import { Series } from '../lib/series.js';
import { getHistory } from '../lib/history.js';
import {
  api, btn, busy, deviceHref, LONG_TIMEOUT, emit, fill, guardUnsaved, h, icon, iconBtn,
  loadDevices, on, PAGES, reportError, storage, store, svg, toast, unsavedWork,
} from '../core.js';
import {
  confirmDialog, fader, infoTip, note, numberInput, poll,
  segmented, selectInput, textInput,
} from '../ui.js';
import { onThisPc } from '../shell.js';
import { fanChannelsOf, findDevice, loadFans, patchDevice } from '../data.js';
import { curveEditor } from '../editors/curve.js';
import { pawnioNotice } from '../pawnio.js';
import { adminButton } from './performance.js';
import { importButton } from './fan-import.js';
import { measuredText, openFanTest } from './fan-test.js';
import { CdElement, icon as litIcon } from '../base/element.js';
import { litPage } from '../base/page.js';
import { html, live, nothing, repeat, svg as litSvg } from '../base/lit.js';
import '../kit/button.js';
import '../kit/card.js';
import '../kit/dialog.js';
import '../kit/display.js';
import '../kit/fans.js';
import '../kit/graph.js';
import '../kit/help.js';
import '../kit/layout.js';
import '../kit/list.js';
import '../kit/number.js';
import '../kit/segmented.js';
import '../kit/select.js';
import '../kit/setting-row.js';
import '../kit/switch.js';
import '../kit/tabs.js';
import { tileText } from '../kit/tile.js';
import { actions } from '../kit/menu.js';

/** Whether a name says a pump is there, as the service reads it (`fans/measured.rs`). */
const namesAPump = (/** @type {string} */ name) => /pump|pompe|bomba/i.test(name);

/** The page's words (lib/i18n.js), in one place. */
const tr = messages('cooling', {
  title: 'Cooling',
  'tab.fans': 'Fans and pumps',
  'tab.curves': 'Curves',
  allCurves: 'All curves',
  loading: 'Loading…',
  loadFailed: 'Couldn’t load fan control: {why}',
  older: 'Fan control needs a newer version of the Candela service. Everything else keeps working.',
  otherPc: 'Fan control can only be changed on the PC Candela runs on. Here you can watch the fans.',
  noChannels: 'No fans or pumps to control',
  noChannelsText: 'Devices with fan or pump channels, such as a fan hub or an AIO, appear here.',
  noDeviceChannels: 'No fan channels',
  noDeviceChannelsText: 'This device reports no fan or pump channels.',
  missing: 'This channel isn’t here',
  missingText: 'Its device may be unplugged or turned off.',
  notFound: 'Not found',
  reconnect: 'Reconnect',
  reconnectFailed: 'Couldn’t reconnect {name}',
  forgetDevice: 'Forget {name}?',
  forgetDeviceText: 'Candela deletes the settings it keeps for {fans}: speeds and names. Do this when the device is out of the PC for good.',
  forgetDeviceFailed: 'Couldn’t forget {name}',
  graphicsCard: 'Graphics card',
  openPerformance: 'Open the Performance page',
  // A channel's and a curve's context menu.
  'menu.open': 'Open',
  'menu.close': 'Close',
  'menu.mode': 'Mode',
  'menu.curve': 'Open the curve “{name}”',
  'menu.device': 'Open the device',
  'menu.delete': 'Delete…',
  profile: 'Cooling profile',
  aboutProfile: 'About the cooling profile',
  profileHelp: 'Sets every fan and pump to the same preset, as the cooling hotkeys do. Pumps use their own preset of that name, which never goes below the pump minimum. Custom: the channels have different modes, each set on its own; picked after a profile, each fan and pump goes back to what it ran before. Until you pick a profile, or a mode on a row, Candela leaves every fan and pump alone.',
  custom: 'Custom',
  customTitle: 'The fans and pumps have different modes',
  speed: 'Speed',
  speedGraph: '{name}: speed, last 10 minutes',
  newCurve: 'New curve',
  curvesText: 'Make a curve once, with the sensors it follows, then tick the fans and pumps that use it. Changing the curve changes all of them.',
  noCurves: 'No shared curves yet',
  aboutCurves: 'About shared curves',
  curveMissing: 'This curve isn’t here',
  curveMissingText: 'It may have been deleted.',
  notUsed: 'Not used yet',
  usedBy: 'Used by {names}',
  usedByMore: 'Used by {names} and {n} more',
  discard: 'Discard your changes?',
  discardText: 'Not applied yet: {what}.',
  discardConfirm: 'Discard',

  'mode.unmanaged': 'Leave alone',
  'mode.preset': 'Preset',
  'mode.fixed': 'Fixed',
  'mode.curve': 'Curve',
  'mode.hardware': 'Hardware',
  'mode.card': 'Card',
  'modeHelp.unmanaged': 'Candela doesn’t touch it.',
  'modeHelp.preset': 'Follows a ready-made curve on a temperature.',
  'modeHelp.fixed': 'Runs at one speed, whatever the temperature.',
  'modeHelp.curve': 'A curve on one or more sensors: a shared curve (made once, followed by many fans) or this channel’s own. Edits apply when you press Apply.',
  'modeHelp.hardware': 'Handed back: the motherboard or the device sets the speed.',
  'gpuModeHelp.unmanaged': 'Candela leaves this fan alone: the card sets its speed.',
  'gpuModeHelp.hardware': 'Handed back: the card sets the speed itself, and can stop its fans while it is cool.',
  'state.paused': 'Paused for a game',
  'state.fallback': 'Sensor lost',
  // A curve that follows several sensors runs on the ones still there.
  'state.degraded': 'A sensor is missing',
  'state.stalled': 'Not spinning',
  'state.error': 'Error',
  'state.critical': 'Full speed (too hot)',
  'state.assumed': 'CPU temperature assumed (game)',
  'state.testing': 'Being measured',

  fixedAt: 'Fixed {duty} %',
  curveNamed: 'Curve: {name}',
  curveDeleted: 'Curve (deleted)',
  cardControlShort: 'Card control',
  cardControl: 'The card’s own control',
  hardwareControl: 'Hardware control',
  leftAlone: 'Left alone',
  channelCount: { one: '{n} channel', other: '{n} channels' },
  sensorsHottest: '{sensors} (hottest)',
  sensorsAverage: '{sensors} (average)',
  temperature: 'Temperature',
  takeOver: {
    one: 'Candela will take over {n} channel that the motherboard or the device controls now, as well as the others.',
    other: 'Candela will take over {n} channels that the motherboard or the device control now, as well as the others.',
  },
  takeOverNamed: {
    one: 'Candela will take over {n} channel that the motherboard or the device controls now ({names}), as well as the others.',
    other: 'Candela will take over {n} channels that the motherboard or the device control now ({names}), as well as the others.',
  },
  takeOverConfirm: 'Control them',
  noTemp: 'No temperature',
  noTempAsk: {
    one: 'Candela gets no temperature for {names}, so with a preset it runs at {duty} %.',
    other: 'Candela gets no temperature for {names}, so with a preset they run at {duty} %.',
  },
  noTempMany: 'Candela gets no temperature for {n} channels, so with a preset they run at {duty} %.',
  noTempPawnio: 'Candela reads the CPU’s through PawnIO: Settings › This PC › Components.',
  noTempConfirm: 'Use the preset',

  curveNumber: 'Curve {number}',
  create: 'Create',
  apply: 'Apply',
  revert: 'Revert',
  delete: 'Delete',
  cancel: 'Cancel',
  creating: 'Creating…',
  applying: 'Applying…',
  theNewCurve: 'the new curve',
  theChangesTo: 'the changes to “{name}”',
  quoted: '“{name}”',
  notApplied: 'Not applied yet',
  curveName: 'Curve name',
  name: 'Name',
  noValue: 'no value',
  addSensor: 'Add a sensor',
  addSensorOption: '+ Add a sensor',
  addAnotherOption: '+ Add another',
  chooseSensor: 'Choose a sensor',
  removeSensor: 'Remove {name}',
  combine: 'Combine the sensors',
  hottest: 'Hottest',
  average: 'Average',
  highestDrives: 'The highest value drives the curve',
  hottestDrives: 'The hottest sensor drives the curve',
  averageDrives: 'Their average drives the curve',
  unitsDiffer: 'These sensors measure different things ({units}); the curve compares their numbers as they are.',
  shape: 'Shape',
  smooth: 'Smooth',
  straight: 'Straight',
  startFrom: 'Start from',
  responseSeconds: 'Response time in seconds',
  response: 'Response',
  hysteresis: 'Hysteresis',
  hysteresisIn: 'Hysteresis in {unit}',
  hysteresisTip: 'Speed only changes once the input moved this far, so fans don’t hunt. Response time smooths changes over this many seconds.',
  sensors: 'Sensors',
  sensorsHelp: 'Temperatures, loads (%) or power (W): any value works. With several, the hottest drives the curve, or their average.',
  usedByLabel: 'Used by',
  aboutSensors: 'About the sensors',
  aboutUsedBy: 'About who follows the curve',
  usedByHelp: 'Ticked fans and pumps follow this curve. Unticking one hands it back (Candela stops managing it), unless it follows another curve too. Pumps never go below their minimum.',
  notConnected: 'Not connected now',
  followsWhenBack: 'follows it again when it is back',
  noChannelsYet: 'No fan or pump channels yet.',
  nowOn: 'now on “{name}”',
  nowMode: 'now: {mode}',
  neverBelow: 'never below {floor} %',
  curveMade: '“{name}” made',
  curveApplied: '“{name}” applied',
  curveMadeFollow: { one: '“{name}” made, {n} channel follows it', other: '“{name}” made, {n} channels follow it' },
  curveAppliedFollow: { one: '“{name}” applied, {n} channel follows it', other: '“{name}” applied, {n} channels follow it' },
  saveFailed: 'Couldn\'t save “{name}”',
  deleteTitle: 'Delete “{name}”?',
  deleteFollowed: {
    one: '{n} channel follows it. Candela stops managing it: a fan goes back to the motherboard, a pump to its exit speed.',
    other: '{n} channels follow it. Candela stops managing them: fans go back to the motherboard, pumps to their exit speed.',
  },
  deleteAlso: {
    one: '{n} channel follows it and others: it runs on those.',
    other: '{n} channels follow it and others: they run on those.',
  },
  deleteUnused: 'No channel follows it.',
  deleted: '“{name}” deleted',
  deleteFailed: 'Couldn\'t delete “{name}”',

  channelSettings: '{name} settings',
  channelMode: '{name} mode',
  advanced: 'Advanced',
  mode: 'Mode',
  modesIntro: 'Candela leaves a fan or pump alone until you pick a mode for it.',
  // A line of the modes' help: "Fixed: Runs at one speed, whatever the temperature."
  modeTipLine: '{mode}: {help}',
  aboutModes: 'About the modes',
  unsavedCurveOf: 'the curve of {name}',
  changeFailed: 'Couldn\'t change {name}',
  ownCurve: 'Its own curve',
  shareCurve: '+ Share this curve with other fans…',
  deletedOption: '{id} (deleted)',
  curveChoiceHelp: 'A channel follows its own curve or a shared one, or several at once: the one that asks for the highest speed counts. Shared curves are set up once under Curves (or made from this one) and followed by as many fans and pumps as you like: changing one changes them all.',
  aboutCurveChoice: 'About curves',
  // More curves beside the first: the highest speed counts.
  alsoCurves: 'And',
  addCurve: 'Follow another curve too',
  addCurveOption: '+ Another curve',
  dropCurve: 'Stop following “{name}”',
  asksNow: 'Asks for {duty} % now',
  asksMost: 'Asks for {duty} % now, the most',
  alsoOn: 'also on “{name}”',
  shared: 'Shared curve “{name}” made; tick other fans under Curves to have them follow it',
  shareFailed: 'Couldn\'t share the curve of {name}',
  sharedGone: 'This channel follows a curve that no longer exists, so it runs at its speed for a lost sensor. Pick another curve above.',
  othersFollow: {
    one: '{n} other channel follows “{name}” too; changes here change it as well.',
    other: '{n} other channels follow “{name}” too; changes here change them as well.',
  },
  presetAlways: 'Always {duty} %',
  presetRange: '{low} % at {from} °C, {high} % from {to} °C',
  noPresets: 'The service offers no presets for this channel.',
  sensor: 'Sensor',
  noTempSensors: 'No temperature sensors',
  noSensorValue: 'No value from this sensor right now, so the channel runs at its fallback speed ({duty} %).',
  someSensorsLost: 'No value from {names} right now: the curve follows its other sensors meanwhile.',
  speedOf: '{name} speed',
  pumpFloor: 'The pump never runs below {floor} %.',
  lowestSpeed: 'The lowest speed is {floor} %.',
  applyTo: 'Apply to',
  applyThis: 'This channel',
  applyDevice: 'All fans on this device',
  applyAll: 'All fans',
  applyToo: 'Apply this curve to them too?',
  applyFailed: 'Couldn\'t apply the curve to {name}',
  appliedTo: { one: 'Curve applied to {n} channel', other: 'Curve applied to {n} channels' },
  keptShared: {
    one: '{n} channel that follows a shared curve kept it',
    other: '{n} channels that follow a shared curve kept it',
  },
  dragHelp: 'Drag points; double-click adds one, dragging one off the chart removes it. Arrow keys move the focused point, + and − add and remove. Ctrl+Z undoes. Edits run when you press Apply.',
  aboutDrag: 'How to edit the curve',
  nameExample: 'For example Front intake',
  connected: 'Connected here',
  connectedFan: 'Fan',
  connectedPump: 'Pump',
  connectedHelp: 'A pump never runs below 50 % and gets full speed when it stands still.',
  pumpHeader: 'This header is a pump’s on this board.',
  fallbackLabel: 'Speed if the sensor is lost',
  fallback: 'If the sensor is lost',
  exitLabel: 'Speed when Candela stops',
  onExit: 'When Candela stops',
  handBack: 'Hand back',
  keepSpeed: 'Keep speed',
  setSpeed: 'Set speed',
  exitFixedHelp: 'Its driver always leaves this channel at full speed when Candela stops.',
  // What a test run measured, and what it is used for.
  testFans: 'Test fans…',
  test: 'Test…',
  testAgain: 'Test again…',
  measured: 'Measured',
  aboutMeasured: 'About the measured speeds',
  measuredHelp: 'With its speed measured at each duty, speeds can be shown and set in rpm, a fan that would stand at a speed too low for it is turned off or started cleanly, and Candela sees when it turns slower than it did. The measurement belongs to this PC: exports and profiles leave it out.',
  measuredOn: 'measured {date}',
  forget: 'Forget',
  forgetNamed: 'Forget the measured speeds of {name}',
  forgetFailed: 'Couldn’t forget the measured speeds of {name}',
  otherFans: 'Measured with another controller or number of fans: not used.',
  slower: 'Slower than measured',
  faster: 'Faster than measured',
  offTip: 'The fan was changed, or something slows it down: clean it or test it again.',
  unit: 'Speeds in',
  skip: 'Skip speeds',
  aboutSkip: 'About speeds to skip',
  skipHelp: 'Speeds at which the fan hums or rattles. It goes past them quickly and never stays inside: above the range while it is that warm, else below it. A new range starts around its speed now.',
  skipFrom: '{name}: skip from, in {unit}',
  skipTo: '{name}: skip up to, in {unit}',
  addSkip: 'Add speeds to skip',
  addSkipOption: '+ Add',
  dropSkip: 'Don’t skip {from} to {to} {unit}',

  sameAsMode: 'Same as the mode above',
  fixedSpeed: 'Fixed speed',
  curveOption: 'Curve “{name}”',
  notManaged: 'Not managed',
  deletedCurveMode: 'A deleted curve (the mode above runs)',
  whileProfileChoice: '{channel}: while profile “{profile}” runs',
  whileProfileSpeed: '{channel}: speed in percent while profile “{profile}” runs',
  whileProfile: 'While profile “{profile}” runs',
  whileProfileHelp: 'What this channel runs while profile “{profile}” runs, instead of its mode. In a profile that doesn’t set it, the mode runs.',
  aboutProfileNamed: 'About profile “{profile}”',
  change: 'Change',
  profileLostMode: 'Profile “{profile}” sets a shared curve that was deleted, so the mode below runs.',
  profileSets: 'Profile “{profile}” sets this channel while it runs: {mode}.',
  setInProfile: '{channel}: set in profile “{profile}”',
  modeInProfile: '{channel}: its mode in profile “{profile}”',
  profileFailed: 'Couldn\'t change profile “{profile}”',
  removeAsk: 'Remove the fans from profile “{profile}”?',
  removeText: {
    one: 'Profile “{profile}” stops setting {n} channel: it runs its mode again, also when “{profile}” runs later.',
    other: 'Profile “{profile}” stops setting {n} channels: each runs its mode again, also when “{profile}” runs later.',
  },
  remove: 'Remove',
  profileSetsList: 'Profile “{profile}” sets {channels} while it runs.',
  removeFrom: 'Remove from “{profile}”',
  removing: 'Removing…',
  profileNoFans: 'Profile “{profile}” sets no fans now',
  useEverywhere: 'Use {name} everywhere?',
  presetOn: { one: '{name} on {n} channel', other: '{name} on {n} channels' },
  customBack: 'Each fan and pump is back on its own settings',
  customNothing: 'Nothing to go back to: no fan or pump ran anything else before a profile',

  'fact.gpuSpeeds': 'speeds {min}–{max} %',
  'fact.gpuStops': 'only the card’s own control stops it',
  'fact.gpuBack': 'goes back to the card whenever Candela lets go',
  'fact.fans': { one: '{n} fan', other: '{n} fans' },
  'fact.lowest': 'lowest speed {duty} %',
  'fact.pumpMin': 'pump minimum {floor} %',
  'fact.canStop': 'can stop',
  'fact.neverStops': 'never stops',
  'fact.noHandBack': 'nothing takes it over when Candela stops, so it is set to a speed (when the PC shuts down or restarts, it keeps the speed it runs at)',
  adminNeeded: 'Setting these fans needs administrator rights.',
  adminText: 'Run with administrator rights sets Candela up to start with them (Windows asks once) and restarts it now. Reading needs none.',

  'safety.card': 'When a part gets too hot',
  'safety.about': 'About the fan safety',
  'safety.cardHint': 'When the CPU, the graphics card or the coolant gets too hot, every fan and pump Candela controls runs at full speed until it has cooled down. The coolant counts when your curves follow it, or when Candela reads it from the cooler itself. Channels Candela leaves alone are not touched.',
  'safety.on': 'Full speed when too hot',
  'safety.coolant': 'Coolant',
  'safety.limit': '{part}: full speed at',
  'safety.limitNumber': '{part}: full speed at, in °C',
  'safety.below': 'Slow down again',
  'safety.belowText': 'This far below the limit, the curves take over again.',
  'safety.belowNumber': 'Slow down again this far below the limit, in °C',
  'safety.game': 'CPU during a game',
  'safety.gameCard': 'During a game',
  'safety.gameText': 'The CPU temperature curves assume while a game pauses graphics-card or RAM lighting.',
  'safety.gameHelp': 'While an auto-profile rule pauses graphics-card or RAM lighting, Candela doesn’t read the CPU temperature through PawnIO. Curves that follow it then assume this temperature instead of running at their fallback speed for the whole game.',
  'safety.gameNumber': 'CPU temperature assumed during a game, in °C',
  'safety.older': 'The fan safety needs a newer version of the Candela service.',
  'safety.failed': 'Couldn’t change the fan safety',
  'safety.title': 'Fan safety',

  // The strip over the tabs: the cooling profile, the temperatures, the safety.
  'strip.label': 'Cooling now',
  'strip.allAlone': 'All left alone',
  'part.curve': { one: '{n} on a curve', other: '{n} on curves' },
  'part.preset': { one: '{n} on a preset', other: '{n} on presets' },
  'part.fixed': { one: '{n} fixed', other: '{n} fixed' },
  'part.hardware': { one: '{n} handed back', other: '{n} handed back' },
  'part.alone': { one: '{n} left alone', other: '{n} left alone' },
  'strip.temps': 'Temperatures now',
  'strip.gpu': 'GPU',
  'strip.limit': 'The safety runs every fan and pump at full speed from {limit} °C.',
  'strip.limitCoolant': 'The safety runs every fan and pump at full speed from {limit} °C, when your curves follow this coolant or Candela reads it from the cooler itself.',
  noReading: 'No reading',
  'strip.safetyOn': 'Safety on',
  'strip.safetyOff': 'Safety off',
  'strip.safetyActive': 'Safety: full speed now',
  'unkept.what': 'From a file, not kept yet: {what}',
  'unkept.about': 'About settings from a file',
  'unkept.help': 'These settings came with a file you imported. Until you keep them, each fan and pump runs at least as fast as Balanced (full speed without the CPU’s temperature), a graphics card’s fans stay with the card, and the safety uses the more careful temperatures. Look through them, then press Keep.',
  'unkept.safety': 'Safety',
  'unkept.keep': 'Keep',
  'unkept.keeping': 'Keeping…',
  'unkept.kept': 'Imported fan settings kept',
  'unkept.failed': 'Couldn’t keep them: {why}',
  'strip.safetyLimits': 'Full speed when too hot: CPU {cpu} °C, graphics card {gpu} °C, coolant {coolant} °C',

  // The board: its columns, and what a row says a channel runs on.
  'col.channel': 'Fan or pump',
  'col.speed': 'Speed',
  'col.duty': 'Set to',
  'col.recent': 'Last 5 min',
  'col.mode': 'Mode',
  'col.follows': 'Runs on',
  'row.ownCurve': 'Own curve',
  'row.preset': '{name} preset',
  'row.leftAlone': 'Candela doesn’t touch it',
  'row.hardware': 'The motherboard or the device sets it',
  'row.card': 'The card sets it',
  'row.byProfile': 'Set by profile “{profile}”',
  locked: 'Can’t set speeds',
  trendGraph: '{name}: speed and {sensors}, last 10 minutes',

  // An open channel left alone or handed back: what sets it, and the presets to start from.
  'idle.unmanaged': 'Candela doesn’t touch this channel: whatever set its speed before still does (the device’s own setting, or the motherboard’s fan curve in its BIOS).',
  'idle.unmanagedNoBack': 'Candela doesn’t touch this channel, and nothing else sets these fans: they keep the last speed they were given.',
  'idle.hardware': 'Handed back: the motherboard or the device sets the speed.',
  'idle.gpu': 'The card sets its fan speed itself, and may stop its fans while it is cool.',
  'idle.suggest': 'Start from a preset',
  'idle.or': 'Or choose Fixed or Curve as its mode to set your own.',
  'idle.orAbove': 'Or pick Fixed or Curve above to set your own.',
  openCurve: 'Open in Curves',
  // Advanced's summary: "Lowest speed 10 %, never stops, if the sensor is lost 100 %, when Candela stops: hand back".
  'adv.renamed': 'named “{name}”',
  'adv.fallback': 'if the sensor is lost {duty} %',
  'adv.exitBack': 'when Candela stops: hand back',
  'adv.exitKeep': 'when Candela stops: keep speed',
  'adv.exitDuty': 'when Candela stops: {duty} %',
  'adv.skip': 'skips {ranges} %',
});

/* ═════════════════════════════ Fan control ═════════════════════════════ */

const FAN_MODES = [
  ['unmanaged', tr('mode.unmanaged')],
  ['preset', tr('mode.preset')],
  ['fixed', tr('mode.fixed')],
  ['curve', tr('mode.curve')],
  ['hardware', tr('mode.hardware')],
];
const FAN_MODE_HELP = {
  unmanaged: tr('modeHelp.unmanaged'),
  preset: tr('modeHelp.preset'),
  fixed: tr('modeHelp.fixed'),
  curve: tr('modeHelp.curve'),
  hardware: tr('modeHelp.hardware'),
};
const FAN_STATE = {
  ok: null,
  unmanaged: null,
  paused: ['warn', tr('state.paused')],
  fallback: ['warn', tr('state.fallback')],
  // A curve that follows several sensors runs on the ones still there.
  degraded: ['warn', tr('state.degraded')],
  stalled: ['bad', tr('state.stalled')],
  error: ['bad', tr('state.error')],
  // The safety override: a temperature the curves follow got critical.
  critical: ['bad', tr('state.critical')],
  // A game's rule keeps Candela off PawnIO: the CPU temperature is assumed.
  assumed: ['warn', tr('state.assumed')],
  // A test run measures it (fan-test.js): it stands and starts as that needs.
  testing: ['warn', tr('state.testing')],
};

// A graphics card's fans: "hand back" is the card's own control.
const GPU_MODE_HELP = {
  unmanaged: tr('gpuModeHelp.unmanaged'),
  hardware: tr('gpuModeHelp.hardware'),
};
const GPU_SPEED_MODES = ['preset', 'fixed', 'curve'];

/** The sensors an own curve or a preset combines beside its first (the service lists that one among them). */
const moreSensorsOf = (cfg) => (cfg?.sensors || []).filter((x) => x !== cfg.sensor);
/** The sensors a channel's preset runs on, as the service says (it leaves out a coolant, a difference, what isn't °C). */
const presetSensorsOf = (c, fallback) => (Array.isArray(c?.preset_sensors) && c.preset_sensors.length ? c.preset_sensors : [fallback].filter(Boolean));
const chanKey = (c) => `${c.device}/${c.channel}`;
const chanName = channelName;
const fanPresets = (kind) => (store.fans?.presets || []).filter((p) => (p.kind || 'fan') === (kind === 'pump' ? 'pump' : 'fan'));
/** A preset's name by its id. */
const presetTitle = (kind, id) => {
  const p = fanPresets(kind).find((x) => x.id === id);
  return p ? presetWords(p).name : humanize(id || 'preset');
};
const fanSensor = (id) => (store.fans?.sensors || []).find((s) => s.id === id) || null;
function defaultSensor(c = null) {
  const list = store.fans?.sensors || [];
  // A graphics card's fans follow its temperature.
  if (c?.gpu && list.some((s) => s.id === 'gpu.temp')) return 'gpu.temp';
  return (list.find((s) => /cpu/i.test(s.id) && /temp|tctl|package/i.test(`${s.id} ${s.name}`)) || list.find((s) => s.unit === '°C') || list[0] || null)?.id || null;
}

/** A channel's mode, short enough for its row: "Balanced" / "Fixed 70 %" / "Curve: Case intake" / "Left alone". */
function fanModeText(c) {
  const cfg = c.config || {};
  switch (cfg.mode) {
    case 'preset': return presetTitle(c.kind, cfg.preset);
    case 'fixed': return tr('fixedAt', { duty: Math.round(num(cfg.duty, 50)) });
    case 'curve': {
      const ids = followedCurves(cfg);
      if (ids.length > 1) return tr('curveNamed', { name: ids.map(curveName).join(' + ') });
      if (!cfg.curve) return tr('mode.curve');
      const cv = fanCurve(cfg.curve);
      return cv ? tr('curveNamed', { name: cv.name }) : tr('curveDeleted');
    }
    case 'hardware': return c.gpu ? tr('cardControlShort') : tr('mode.hardware');
    default: return tr('leftAlone');
  }
}

/** Whether speeds of a measured fan are shown in rpm (this browser's choice). */
const inRpm = () => storage.get('fan-unit') === 'rpm';

/** Opens the test run's dialog for `list`, with `only` ticked (else every one that can be measured now). */
function testFans(list, only = null) {
  openFanTest(list.map((c) => ({
    device: c.device, channel: c.channel, name: chanName(c), device_name: c.gpu?.name || findDevice(c.device)?.name || c.device_name || c.device, no_test: c.no_test ?? null,
  })), only);
}

/** One word for a device menu: the mode of its channels. */
export function fanSummary(devId) {
  const chans = fanChannelsOf(devId);
  if (!chans.length) return '';
  const texts = [...new Set(chans.map((c) => {
    const cfg = c.config || {};
    if (cfg.mode === 'preset') return presetTitle(c.kind, cfg.preset);
    if (cfg.mode === 'fixed') return `${Math.round(num(cfg.duty))} %`;
    if (cfg.mode === 'curve') return cfg.curve || cfg.curves?.length ? followedCurves(cfg).map(curveName).join(' + ') : tr('mode.curve');
    if (cfg.mode === 'hardware') return tr('mode.hardware');
    return tr('leftAlone');
  }))];
  return texts.length === 1 ? texts[0] : tr('channelCount', { n: chans.length });
}

/**
 * Asks before Candela takes over channels it leaves alone or has handed back now;
 * true when there are none or the person agrees.
 */
async function confirmTakeOver(list, title) {
  const idle = list.filter((c) => ['unmanaged', 'hardware'].includes(c.config?.mode || 'unmanaged'));
  if (!idle.length) return true;
  return confirmDialog({
    title,
    message: idle.length <= 4 ? tr('takeOverNamed', { n: idle.length, names: formatList(idle.map(chanName)) }) : tr('takeOver', { n: idle.length }),
    confirm: tr('takeOverConfirm'), danger: false,
  });
}

/**
 * Asks before a preset where it would run without a temperature: at the channel's speed for a lost sensor,
 * full speed unless it was changed. True when nothing has to be asked.
 */
async function confirmNoTemperature(list) {
  const value = (/** @type {string} */ id) => typeof fanSensor(id)?.value === 'number';
  const lost = list.filter((c) => !c.gpu && !presetSensorsOf(c, c.config?.sensor || defaultSensor(c)).some(value));
  if (!lost.length) return true;
  const duty = Math.round(Math.max(...lost.map((c) => num(c.config?.fallback_duty, 100))));
  const what = lost.length <= 4 ? tr('noTempAsk', { n: lost.length, names: formatList(lost.map(chanName)), duty }) : tr('noTempMany', { n: lost.length, duty });
  return confirmDialog({
    title: tr('noTemp'), message: store.status?.platform === 'windows' ? `${what} ${tr('noTempPawnio')}` : what,
    confirm: tr('noTempConfirm'), danger: false,
  });
}

async function putFan(c, config) {
  const res = await api.put(`/api/fans/${enc(c.device)}/${enc(c.channel)}`, config);
  const fresh = isObj(res) && res.channel ? res : null;
  const list = store.fans?.channels || [];
  const i = list.findIndex((x) => chanKey(x) === chanKey(c));
  if (i >= 0) list[i] = fresh ? { ...list[i], ...fresh } : { ...list[i], config: { ...list[i].config, ...config } };
  emit('fans', store.fans);
  return i >= 0 ? list[i] : c;
}

/* ─── Curve glyphs (the maths is in lib/curve.js) ─── */

/** The path of a small curve glyph, `w` by `hh`. */
function glyphPath(points, w = 72, hh = 32) {
  const f = curveFn(points || [], true);
  // Temperature curves over 20 to 100 °C as before; others (watts, loads) over their own points.
  const xs = (points || []).map((p) => num(p[0]));
  let [x0, x1] = [20, 100];
  if (xs.length && (Math.min(...xs) < 20 || Math.max(...xs) > 100)) {
    const lo = Math.min(...xs), hi = Math.max(...xs), pad = (hi - lo) * 0.15 || 10;
    [x0, x1] = [lo - pad, hi + pad];
  }
  let d = '';
  for (let k = 0; k <= 24; k++) {
    const t = x0 + ((x1 - x0) * k) / 24;
    const x = (k / 24) * w, y = hh - 2 - (clamp(f(t), 0, 100) / 100) * (hh - 4);
    d += `${k ? 'L' : 'M'}${r2(x)} ${r2(y)}`;
  }
  return d;
}

/** A small curve glyph for preset cards. */
function curveGlyph(points, w = 72, hh = 32) {
  return svg('svg', { class: 'glyph', viewBox: `0 0 ${w} ${hh}`, width: w, height: hh, 'aria-hidden': 'true' }, svg('path', { d: glyphPath(points, w, hh) }));
}

/** The same glyph in a Lit template (the list of shared curves). */
const curveGlyphLit = (points, w = 56, hh = 28) => html`<svg class="glyph" viewBox=${`0 0 ${w} ${hh}`} width=${w} height=${hh} aria-hidden="true">${litSvg`<path d=${glyphPath(points, w, hh)}></path>`}</svg>`;

/* ─── Shared curves: made once, followed by many channels ─── */

const fanCurves = () => (Array.isArray(store.fans?.curves) ? store.fans.curves : []);
const fanCurve = (id) => fanCurves().find((x) => x.id === id) || null;
const sensorLabel = (id) => { const s = fanSensor(id); return s?.name ? sourceName(s.name) : id; };
/** A followed curve's name: a shared one's, or that it is the channel's own (`null`). */
const curveName = (id) => (id ? fanCurve(id)?.name || tr('deletedOption', { id }) : tr('row.ownCurve'));

/** What a curve on `sensors` reads now, as the service combines them. */
function curveInputNow(sensors, combine) {
  const vals = (sensors || []).map((id) => fanSensor(id)?.value).filter((v) => typeof v === 'number');
  if (!vals.length) return undefined;
  return combine === 'average' ? vals.reduce((a, b) => a + b, 0) / vals.length : Math.max(...vals);
}

/**
 * The highest value of the last day of readings without a usual range (a
 * calculated sensor in watts), from the history; `null` while asked or unknown.
 * @type {Map<string, number|null>}
 */
const dayHigh = new Map();

/** Asks the history for the day's highest of those `sensors` that need one, then calls `then` once if any came. @param {string[]} sensors @param {() => void} then */
function loadDayHigh(sensors, then) {
  const ids = (sensors || []).filter((id) => {
    const s = fanSensor(id);
    return s && s.unit && s.unit !== '°C' && s.unit !== '%' && !Array.isArray(s.range) && !dayHigh.has(id);
  });
  if (!ids.length) return;
  for (const id of ids) dayHigh.set(id, null);
  getHistory({ readings: ids, from: '-1d', step: 600 }).then((a) => {
    let any = false;
    for (const r of a?.readings || []) {
      const vals = (r.max ?? r.v ?? []).filter((/** @type {unknown} */ v) => typeof v === 'number');
      if (ids.includes(r.name) && vals.length) { dayHigh.set(r.name, Math.max(...vals)); any = true; }
    }
    if (any) then();
  }, () => { /* no history: the value now */ });
}

/** The chart's x axis for a curve on `sensors` through `points`: unit, title and range. */
function curveAxis(sensors, points) {
  const s = fanSensor(sensors?.[0]);
  const unit = s?.unit || '°C';
  const names = (sensors || []).map(sensorLabel);
  const title = `${names.length ? names.join(' / ') : tr('temperature')}, ${unit}`;
  const small = unit === '°C' || unit === '%';
  // Other units over the reading's usual range (a graphics card 0 to 600 W), else
  // up to the day's highest, so a curve can be drawn while the PC idles.
  const usual = Array.isArray(s?.range) && s.range.length === 2 ? s.range.map(Number) : null;
  const high = Math.max(num(dayHigh.get(sensors?.[0] || '')), num(s?.value));
  let [a, b] = unit === '°C' ? (/coolant|liquid|water/i.test(`${s?.id} ${s?.name}`) ? [20, 60] : [20, 100])
    : unit === '%' ? [0, 100] : usual ? [Math.min(0, usual[0]), usual[1]] : [0, Math.max(100, high * 1.2)];
  const pad = small ? 5 : (b - a) / 20;
  for (const q of points || []) { a = Math.min(a, q[0] - pad); b = Math.max(b, q[0] + pad); }
  const round = small ? 10 : b - a <= 20 ? 1 : b - a <= 200 ? 10 : 50;
  return { unit, title, range: [Math.max(0, Math.floor(a / round) * round), Math.ceil(b / round) * round] };
}

/** "CPU, GPU (hottest)" */
function curveSensorsText(c) {
  const names = (c?.sensors || []).map(sensorLabel);
  return names.length > 1 ? tr(c.combine === 'average' ? 'sensorsAverage' : 'sensorsHottest', { sensors: names.join(', ') }) : names[0] || '';
}

/**
 * The curves a channel (or a profile, for it) follows beside the first: each with
 * what it asks for now, a way to drop it, and a list to add another. Empty while
 * there is no shared curve to add. `onChange(ids)` gets the new list.
 * @param {{ first: string | null, more: string[], onChange: (ids: string[]) => void }} o
 */
function moreCurves({ first, more, onChange }) {
  const left = fanCurves().filter((x) => x.id !== first && !more.includes(x.id));
  /** @type {HTMLElement[]} */
  const values = [];
  const chips = more.map((id) => {
    const value = h('b', { class: 'tnum' });
    values.push(value);
    return h('span', { class: 'sensor-chip', 'data-curve': id },
      fanCurve(id) ? h('a', { class: 'fan-curve-link', href: `#/cooling/curves/${enc(id)}` }, curveName(id)) : curveName(id), value,
      iconBtn('x', tr('dropCurve', { name: curveName(id) }), () => onChange(more.filter((x) => x !== id)), { class: 'sm' }));
  });
  const add = left.length && more.length + 1 < CURVE_LIMITS.curves ? selectInput({
    label: tr('addCurve'), value: '',
    options: [{ value: '', label: tr('addCurveOption') }, ...left.map((x) => ({ value: x.id, label: `${x.name} (${curveSensorsText(x)})` }))],
    onChange: (v) => { if (add) add.value = ''; if (v) onChange([...more, v]); },
  }) : null;
  if (add) add.dataset.role = 'curve-add';
  const el = h('div', { class: 'inline more-sensors', 'data-role': 'more-curves', hidden: !chips.length && !add }, chips, add);
  return {
    el,
    /** What each asks for now, the leading one marked: `now` as the service lists them, `firstEl` for the first one's. */
    live(now, firstEl = null) {
      const lead = leadingCurve(now);
      [firstEl, ...values].forEach((x, i) => {
        if (!x) return;
        const duty = more.length && typeof now?.[i]?.duty === 'number' ? Math.round(now[i].duty) : null;
        x.textContent = duty === null ? '' : `${duty} %`;
        x.title = duty === null ? '' : tr(i === lead ? 'asksMost' : 'asksNow', { duty });
        x.classList.toggle('faint', i !== lead);
      });
    },
  };
}

/**
 * The editor of one shared curve, or of a new one (`curve` null): its name, the
 * sensors it follows (one or more, the hottest or their average), the curve, its
 * tuning and, unless `channels: false`, the fans and pumps that follow it. Apply
 * saves it, and every channel following it changes at once. `onDone(curve | null)`
 * runs after a save or a delete.
 */
function sharedCurveEditor(curve, { onDone, onCancel, channels: showChannels = true } = {}) {
  const isNew = !curve;
  const balanced = (fanPresets('fan').find((p) => /balanced/i.test(p.name)) || {}).points;
  const keyOf = followerKey;
  const life = new AbortController();
  const draft = {
    name: curve?.name || tr('curveNumber', { number: fanCurves().length + 1 }),
    sensors: clone(curve?.sensors || [defaultSensor()].filter(Boolean)),
    combine: curve?.combine || 'max',
    points: clone(curve?.points || balanced || [[30, 30], [60, 55], [80, 100]]),
    smooth: curve ? curve.smooth !== false : true,
    hysteresis: num(curve?.hysteresis, 2),
    response_s: num(curve?.response_s, 2),
    channels: (curve?.channels || []).map(keyOf),
  };
  const saved = JSON.stringify(draft);
  let editor = null;
  const el = h('div', { class: 'shared-curve' });
  const applyBtn = btn(isNew ? tr('create') : tr('apply'), () => apply(), { primary: true, sm: true });
  const revertBtn = isNew ? null : btn(tr('revert'), () => { Object.assign(draft, JSON.parse(saved)); renderAll(); }, { sm: true, icon: 'undo' });
  const deleteBtn = isNew ? null : btn(tr('delete'), () => remove(), { sm: true, ghost: true, icon: 'trash' });
  const cancelBtn = onCancel ? btn(tr('cancel'), () => onCancel(), { sm: true, ghost: true }) : null;
  const dirtyText = h('span', { class: 'help' });
  const changed = () => JSON.stringify(draft) !== saved;
  guardUnsaved(() => (changed() ? (isNew ? tr('theNewCurve') : tr('theChangesTo', { name: curve.name })) : null), life.signal);
  function sync() {
    applyBtn.disabled = (!isNew && !changed()) || !draft.sensors.length || !draft.name.trim();
    if (revertBtn) revertBtn.disabled = !changed();
    dirtyText.textContent = !isNew && changed() ? tr('notApplied') : '';
  }

  const nameIn = textInput({ value: draft.name, label: tr('curveName'), maxlength: 64, live: true, onChange: (v) => { draft.name = v; sync(); } });

  // Sensors: one or more, with their values now.
  const sensorsBox = h('div', { class: 'inline more-sensors' });
  const unitsNote = h('p', { class: 'help warn-text', hidden: true });
  /** Each chosen sensor's value element, refreshed in place by live(). */
  const chipValues = new Map();
  const sensorValueText = (s) => (typeof s?.value === 'number' ? ` ${fmtValue(s.value, s.unit)} ${s.unit || ''}` : ` ${tr('noValue')}`);
  /** New readings: only the values change, so an open "Add a sensor" menu stays open. */
  function refreshSensorValues() {
    for (const [id, valueEl] of chipValues) {
      const s = fanSensor(id);
      valueEl.textContent = sensorValueText(s);
      valueEl.className = typeof s?.value === 'number' ? 'tnum' : 'faint';
    }
  }
  function renderSensors() {
    const all = store.fans?.sensors || [];
    const add = selectInput({
      label: tr('addSensor'), value: '',
      options: [{ value: '', label: draft.sensors.length ? tr('addSensorOption') : tr('chooseSensor') },
        ...all.filter((x) => !draft.sensors.includes(x.id)).map((x) => ({ value: x.id, label: `${sourceName(x.name)}${typeof x.value === 'number' ? `, ${fmtValue(x.value, x.unit)} ${x.unit || ''}` : ''}` }))],
      onChange: (v) => { if (v) { draft.sensors.push(v); sensorsChanged(); } },
    });
    chipValues.clear();
    fill(sensorsBox,
      draft.sensors.map((id, i) => {
        const s = fanSensor(id);
        const valueEl = h('b', { class: typeof s?.value === 'number' ? 'tnum' : 'faint' }, sensorValueText(s));
        chipValues.set(id, valueEl);
        return h('span', { class: 'sensor-chip' }, sensorLabel(id), valueEl,
          draft.sensors.length > 1 ? iconBtn('x', tr('removeSensor', { name: sensorLabel(id) }), () => { draft.sensors.splice(i, 1); sensorsChanged(); }, { class: 'sm' }) : null);
      }),
      draft.sensors.length < CURVE_LIMITS.sensors ? add : null,
      draft.sensors.length > 1 ? segmented({
        label: tr('combine'), value: draft.combine, cls: 'sm',
        options: [{ value: 'max', label: tr('hottest'), title: tr('highestDrives') }, { value: 'average', label: tr('average'), title: tr('averageDrives') }],
        onChange: (v) => { draft.combine = v; sync(); editor?.redrawLive(); },
      }) : null);
    const units = [...new Set(draft.sensors.map((id) => fanSensor(id)?.unit).filter(Boolean))];
    unitsNote.hidden = units.length < 2;
    unitsNote.textContent = tr('unitsDiffer', { units: formatList(units) });
  }
  function sensorsChanged() { renderSensors(); buildEditor(); sync(); }

  // The curve itself.
  const editorSlot = h('div');
  const hystUnit = h('span', { class: 'unit' });
  function buildEditor() {
    editor?.destroy();
    const ax = curveAxis(draft.sensors, draft.points);
    loadDayHigh(draft.sensors, buildEditor);
    editor = curveEditor({
      points: draft.points, smooth: draft.smooth, limits: {}, kind: 'fan', range: ax.range, axis: ax.title, unit: ax.unit, tall: true,
      live: () => { const v = curveInputNow(draft.sensors, draft.combine); return typeof v === 'number' ? { temp: v } : null; },
      onChange: (pts) => { draft.points = pts; sync(); },
    });
    fill(editorSlot, editor.el);
    hystUnit.textContent = ax.unit;
  }
  const smoothSeg = segmented({ label: tr('shape'), value: draft.smooth ? 'smooth' : 'straight', cls: 'sm', options: [{ value: 'smooth', label: tr('smooth') }, { value: 'straight', label: tr('straight') }], onChange: (v) => { draft.smooth = v === 'smooth'; editor.setSmooth(draft.smooth); sync(); } });
  const startFrom = h('div', { class: 'inline start-from' }, h('span', { class: 'help' }, tr('startFrom')),
    fanPresets('fan').map((p) => btn(presetWords(p).name, () => editor.set(clone(p.points)), { sm: true, ghost: true })));
  const respIn = numberInput({ value: draft.response_s, min: 0, max: CURVE_LIMITS.response_s, step: 0.5, label: tr('responseSeconds'), width: '72px', onChange: (v) => { draft.response_s = v; sync(); } });
  const hystIn = numberInput({ value: draft.hysteresis, min: 0, max: CURVE_LIMITS.hysteresis, step: 0.5, label: tr('hysteresis'), width: '72px', onChange: (v) => { draft.hysteresis = v; sync(); } });

  // Who follows it.
  const chanBox = h('div', { class: 'curve-channels' });
  function renderChannels() {
    const list = store.fans?.channels || [];
    const byDev = new Map();
    for (const c of list) { if (!byDev.has(c.device)) byDev.set(c.device, []); byDev.get(c.device).push(c); }
    // Followers on devices that aren't connected now stay followers; they can be dropped here.
    const away = absentFollowers(draft.channels, list);
    const lowest = Math.min(...draft.points.map((p) => num(p[1])));
    const awayBox = away.length ? h('fieldset', { class: 'cc-dev' }, h('legend', {}, tr('notConnected')),
      away.map((f) => {
        const key = keyOf(f);
        const input = h('input', { type: 'checkbox', checked: draft.channels.includes(key) });
        input.addEventListener('change', () => {
          draft.channels = input.checked ? [...draft.channels, key] : draft.channels.filter((k) => k !== key);
          sync();
        });
        return h('label', { class: 'cc-chan' }, input, icon('fan'), h('span', {}, `${findDevice(f.device)?.name || f.device}, ${f.channel}`),
          h('small', { class: 'help' }, tr('followsWhenBack')));
      })) : null;
    fill(chanBox, !list.length && !away.length ? h('p', { class: 'help' }, tr('noChannelsYet')) : [...[...byDev].map(([dev, chans]) => h('fieldset', { class: 'cc-dev' },
      h('legend', {}, findDevice(dev)?.name || chans[0].device_name || dev),
      chans.map((c) => {
        const key = keyOf(c);
        const input = h('input', { type: 'checkbox', checked: draft.channels.includes(key) });
        input.addEventListener('change', () => {
          draft.channels = input.checked ? [...draft.channels, key] : draft.channels.filter((k) => k !== key);
          sync();
        });
        const cfg = c.config || {};
        const on1 = followedCurves(cfg);
        const others = on1.filter((x) => x !== (curve?.id ?? '')).map(curveName).join(' + ');
        const now = curve && on1.includes(curve.id) ? (others ? tr('alsoOn', { name: others }) : null)
          : cfg.mode === 'curve' && (cfg.curve || on1.length > 1) ? tr('nowOn', { name: others })
            : cfg.mode && cfg.mode !== 'unmanaged' ? tr('nowMode', { mode: fanModeText(c) }) : null;
        const floorPct = c.kind === 'pump' ? num(c.limits?.floor, num(c.limits?.min_duty, 0)) : 0;
        const notes = [now, floorPct > lowest ? tr('neverBelow', { floor: floorPct }) : null].filter(Boolean);
        return h('label', { class: 'cc-chan' }, input, icon(c.kind === 'pump' ? 'pump' : 'fan'), h('span', {}, chanName(c)),
          notes.length ? h('small', { class: 'help' }, notes.join(', ')) : null);
      }))), awayBox]);
  }

  async function apply() {
    const body = { name: draft.name.trim(), sensors: draft.sensors, combine: draft.combine, points: draft.points, smooth: draft.smooth, hysteresis: draft.hysteresis, response_s: draft.response_s };
    // Every follower, also those on devices that aren't connected now: a list of
    // only the connected ones would drop the others.
    if (showChannels) body.channels = followersOf(draft.channels);
    await busy(applyBtn, async () => {
      try {
        const res = isNew ? await api.post('/api/fans/curves', body) : await api.put(`/api/fans/curves/${enc(curve.id)}`, body);
        await loadFans(true).catch(() => {});
        const n = Array.isArray(res?.channels) ? res.channels.length : 0;
        const made = { name: res?.name || draft.name, n };
        toast(n ? tr(isNew ? 'curveMadeFollow' : 'curveAppliedFollow', made) : tr(isNew ? 'curveMade' : 'curveApplied', made), { kind: 'ok', timeout: 2400 });
        onDone?.(res);
      } catch (e) { reportError(e, tr('saveFailed', { name: draft.name })); }
    }, isNew ? tr('creating') : tr('applying'));
  }

  async function remove() {
    if (await deleteCurve(curve)) onDone?.(null);
  }

  function renderAll() {
    nameIn.value = draft.name;
    smoothSeg.set(draft.smooth ? 'smooth' : 'straight');
    respIn.value = String(draft.response_s);
    hystIn.value = String(draft.hysteresis);
    renderSensors();
    buildEditor();
    if (showChannels) renderChannels();
    sync();
  }

  el.append(...[
    h('div', { class: 'curve-top' },
      h('label', { class: 'inline' }, h('span', { class: 'lab' }, tr('name')), nameIn),
      h('div', { class: 'inline' }, h('span', { class: 'lab' }, tr('shape')), smoothSeg),
      startFrom),
    h('div', { class: 'opt-line' }, h('span', { class: 'lab inline' }, tr('sensors'),
      infoTip(tr('sensorsHelp'), tr('aboutSensors'))),
    h('div', { class: 'ctl wide' }, sensorsBox, unitsNote)),
    editorSlot,
    h('div', { class: 'curve-bottom' },
      h('label', { class: 'inline' }, h('span', { class: 'lab' }, tr('response')), respIn, h('span', { class: 'unit' }, 's')),
      h('label', { class: 'inline' }, h('span', { class: 'lab' }, tr('hysteresis')), hystIn, hystUnit, infoTip(tr('hysteresisTip')))),
    showChannels ? h('div', { class: 'opt-line cc' }, h('span', { class: 'lab inline' }, tr('usedByLabel'),
      infoTip(tr('usedByHelp'), tr('aboutUsedBy'))),
    h('div', { class: 'ctl wide' }, chanBox)) : null,
    h('div', { class: 'inline curve-actions' }, deleteBtn, h('div', { class: 'inline push' }, dirtyText, revertBtn, cancelBtn, applyBtn)),
  ].filter(Boolean));
  renderAll();
  return {
    el,
    /** Unsaved changes (a new curve counts once anything was set). */
    busy: () => changed(),
    name: () => (isNew ? tr('theNewCurve') : tr('quoted', { name: curve.name })),
    live() { editor?.redrawLive(); refreshSensorValues(); },
    destroy() { life.abort(); editor?.destroy(); el.remove(); },
  };
}

/**
 * The settings of one channel: mode, presets, fixed speed, curve, and the rest.
 * `modes: false` leaves out the choice of mode, for a page that shows it
 * elsewhere (a row of the board): it calls setMode().
 */
function channelDetail(c0, signal, { modes = true } = {}) {
  let c = c0;
  const ctrl = new AbortController();
  signal.addEventListener('abort', () => ctrl.abort());
  const el = h('div', { class: 'fan-detail', role: 'region', 'aria-label': tr('channelSettings', { name: chanName(c) }) });
  let mode = c.config?.mode || 'unmanaged';
  let draft = null;     // curve draft: { points, sensor, smooth, hysteresis, response_s }
  let draftSaved = null; // the draft as saved, to tell whether it changed
  let editor = null;
  let sharedEd = null;  // the shared curve's editor, when the channel follows one
  let previewEd = null; // the chosen preset's curve, drawn large (read only)
  let liveCurves = () => {}; // what each of several followed curves asks for now
  let syncMeasured = (/** @type {any} */ _c) => {}; // the line of what a test run measured
  let saving = false;
  const lim = c.limits || {};
  const floor = c.kind === 'pump' ? num(lim.floor, num(lim.min_duty, 0)) : num(lim.min_duty, 0);
  // Nothing takes these fans over when handed back (the Commander Pro keeps the last
  // speed, wireless fans stop being refreshed): no Hardware mode, no "Hand back".
  const handBack = lim.can_hand_back !== false;
  // The device always takes the channel back by itself: nothing to choose there.
  const exits = lim.only_hands_back !== true;
  // A graphics card's fan: speeds need what the card's info says (administrator rights).
  const gpu = c.gpu || null;

  const seg = segmented({
    label: tr('channelMode', { name: chanName(c) }), value: mode, cls: 'fan-mode',
    options: FAN_MODES.filter(([v]) => handBack || v !== 'hardware' || mode === 'hardware').map(([v, label]) => ({
      value: v, label: gpu && v === 'hardware' ? tr('mode.card') : label,
      disabled: !!gpu?.blocked && GPU_SPEED_MODES.includes(v) && v !== mode,
      title: gpu?.blocked && GPU_SPEED_MODES.includes(v) ? gpuSaid(gpu.blocked) : undefined,
    })),
    onChange: (v) => setMode(v),
  });
  const main = h('div', { class: 'fan-main' });
  const adv = h('details', { class: 'more fan-adv' });
  // What the running profile sets for this channel, over its mode: a line above
  // the mode while it does, the choice itself in Advanced.
  const byProfile = profileRow(c, () => {
    adv.open = true;
    byProfile.control.scrollIntoView?.({ block: 'nearest' });
    byProfile.focus();
  });
  const modeTip = infoTip([
    tr('modesIntro'),
    ...FAN_MODES.filter(([v]) => handBack || v !== 'hardware' || mode === 'hardware')
      .map(([v, label]) => tr('modeTipLine', { mode: gpu && v === 'hardware' ? tr('mode.card') : label, help: (gpu && GPU_MODE_HELP[v]) || FAN_MODE_HELP[v] })),
  ], tr('aboutModes'));
  el.append(byProfile.notice, ...modes ? [h('div', { class: 'fan-mode-head' }, h('h3', { class: 'fan-own-head' }, tr('mode')), modeTip),
    h('div', { class: 'fan-mode-row' }, seg)] : [], main, adv);

  const cfg = () => ({ ...(c.config || {}) });
  /** The channel's own curve has changes that aren't applied. */
  const curveDirty = () => mode === 'curve' && draft !== null && draftSaved !== null && JSON.stringify(draft) !== draftSaved;
  guardUnsaved(() => (curveDirty() ? tr('unsavedCurveOf', { name: chanName(c) }) : null), ctrl.signal);

  /**
   * Sends the fields in `patch` only: the service merges them into what is saved,
   * so a change made meanwhile (another window) isn't put back from this page.
   */
  async function save(patch, what = tr('changeFailed', { name: chanName(c) })) {
    saving = true;
    try {
      c = await putFan(c, patch);
      return true;
    } catch (e) {
      reportError(e, what);
      return false;
    } finally { saving = false; }
  }

  /** The fixed speed's slider, while a speed it was dragged to waits to be sent. */
  let fixedSend = null;
  /** The speed last dragged to, not sent yet (null: none waits). */
  let fixedDuty = null;
  /** Sends a waiting fixed speed now, while the channel is still in Fixed mode. */
  async function sendFixedNow() {
    fixedSend?.cancel();
    const duty = fixedDuty;
    fixedDuty = null;
    if (duty !== null && mode === 'fixed') await save({ mode: 'fixed', duty });
  }

  /** Sets the mode, with what it needs and isn't set yet; false when it couldn't be saved. */
  async function setMode(v) {
    // A speed still waiting goes first: sent after the new mode, it would put Fixed back.
    await sendFixedNow();
    if (v === 'preset' && !(await confirmNoTemperature([c]))) { seg.set(mode); return false; }
    const next = modePatch(cfg(), v, { presets: fanPresets(c.kind), sensor: defaultSensor(c), duty: c.duty, floor, max: num(lim.max_duty, 100) });
    if (await save(next)) { mode = v; draft = null; build(); return true; }
    seg.set(mode);
    return false;
  }

  /** The channel's measured speeds, while speeds are shown in rpm. */
  const rpmOf = () => (inRpm() ? measuredOf(c) : null);
  /** A duty as it is shown and typed: in percent, or in rpm. */
  const shown = (duty) => { const m = rpmOf(); return m ? roundRpm(rpmAt(m, duty)) : Math.round(duty * 10) / 10; };
  const read = (v) => { const m = rpmOf(); return m ? dutyAt(m, v) : v; };
  const unitText = () => (rpmOf() ? 'rpm' : '%');
  /** What the curve's editor needs to show rpm. */
  const curveSpeed = () => (rpmOf() ? { rpm: shown, duty: read } : null);
  /** The limits a curve is drawn with: with the duty the fan was seen to stop under. */
  const curveLimits = () => ({ ...lim, stops_below: measuredOf(c)?.stops_below ?? null });

  /** "Speeds in % | rpm", for a channel that was measured. @param {() => unknown} changed */
  function unitChoice(changed) {
    if (!measuredOf(c)) return null;
    const pick = segmented({
      label: tr('unit'), value: inRpm() ? 'rpm' : 'percent', cls: 'sm',
      options: [{ value: 'percent', label: '%' }, { value: 'rpm', label: 'rpm' }],
      onChange: async (v) => { storage.set('fan-unit', v); await changed(); /** @type {any} */ (el.querySelector('[data-role="speed-unit"] input:checked'))?.focus(); },
    });
    pick.dataset.role = 'speed-unit';
    return pick;
  }

  function build() {
    // The row is built anew: a speed waiting from the old one is not sent late.
    fixedSend?.cancel();
    fixedSend = null;
    fixedDuty = null;
    editor?.destroy();
    editor = null;
    sharedEd?.destroy();
    sharedEd = null;
    previewEd?.destroy();
    previewEd = null;
    draft = null;
    draftSaved = null;
    liveCurves = () => {};
    seg.set(mode);
    fill(main);
    if (mode === 'preset') { main.append(previewSlot, presetCards(), sensorRow()); drawPreview(); }
    else if (mode === 'fixed') main.append(fixedRow());
    else if (mode === 'curve') main.append(...curveChooser(), cfg().curve ? sharedPanel() : curvePanel());
    else main.append(idlePanel());
    buildAdvanced();
  }

  /**
   * Leave alone and Hardware: what sets the channel's speed then, and the
   * presets as quick buttons to let Candela set it.
   */
  function idlePanel() {
    const text = gpu ? tr('idle.gpu') : mode === 'hardware' ? tr('idle.hardware') : handBack ? tr('idle.unmanaged') : tr('idle.unmanagedNoBack');
    const list = fanPresets(c.kind).filter((p) => PROFILE_NAMES.includes(p.id) || PROFILE_NAMES.includes(p.name.toLowerCase()));
    const quick = list.map((p) => {
      const words = presetWords(p);
      const b = btn(words.name, async () => {
        await sendFixedNow();
        if (await confirmNoTemperature([c]) && await save({ mode: 'preset', preset: p.id, ...cfg().sensor ? {} : { sensor: defaultSensor(c) } })) { mode = 'preset'; build(); }
      }, { sm: true, disabled: !!gpu?.blocked });
      b.prepend(curveGlyph(p.points, 28, 14));
      if (words.description) b.title = words.description;
      b.dataset.role = `quick-${p.id}`;
      return b;
    });
    if (!list.length) return h('div', { class: 'fan-idle' }, h('p', {}, text));
    // What sets the channel now, and that Fixed or Curve set your own: behind the "?".
    const help = /** @type {import('../kit/help.js').CdHelp} */ (document.createElement('cd-help'));
    help.label = tr('aboutModes');
    help.text = [text, tr(modes ? 'idle.orAbove' : 'idle.or')];
    return h('div', { class: 'fan-idle' },
      h('p', { class: 'fan-idle-ask' }, tr('idle.suggest'), help),
      h('div', { class: 'fan-idle-quick' }, quick));
  }

  /** What Advanced holds, in one line: the channel's limits and what is set there. */
  function advancedLine() {
    const base = cfg();
    const exit = exitOf(c, base);
    const set = [
      base.label ? tr('adv.renamed', { name: base.label }) : null,
      mode === 'preset' || mode === 'curve' ? tr('adv.fallback', { duty: Math.round(num(base.fallback_duty, c.kind === 'pump' ? 100 : 70)) }) : null,
      GPU_SPEED_MODES.includes(mode) && base.skip?.length ? tr('adv.skip', { ranges: formatList(base.skip.map((/** @type {number[]} */ r) => `${Math.round(r[0])}–${Math.round(r[1])}`), 'unit') }) : null,
      mode !== 'unmanaged' && !gpu && exits ? (exit.on === 'hardware' ? tr('adv.exitBack') : exit.on === 'keep' ? tr('adv.exitKeep') : tr('adv.exitDuty', { duty: Math.round(exit.duty) })) : null,
    ];
    // Its fans are on its row.
    const facts = gpu ? channelFacts(c) : channelFacts(c).filter((f) => f !== tr('fact.fans', { n: num(c.fans) }));
    return sentence([...facts, ...set].filter(Boolean).join(', '));
  }

  /** Which curves it follows: a shared one or its own, and more shared ones beside it. */
  function curveChooser() {
    const cur = cfg().curve || '';
    const more = /** @type {string[]} */ (followedCurves({ ...cfg(), mode: 'curve' }).slice(1));
    const options = [{ value: '', label: tr('ownCurve') },
      ...fanCurves().map((x) => ({ value: x.id, label: `${x.name} (${curveSensorsText(x)})` })),
      { value: '__new', label: tr('shareCurve') }];
    if (cur && !fanCurve(cur)) options.splice(1, 0, { value: cur, label: tr('deletedOption', { id: cur }) });
    const sel = selectInput({
      label: tr('mode.curve'), value: cur, options,
      onChange: async (v) => {
        if (v === '__new') { sel.value = cur; await shareThis(more); return; }
        // One followed beside it already takes the first place.
        const left = more.filter((x) => x !== v);
        const rest = left.length < more.length ? { curves: left.length ? left : null } : {};
        if (await save({ mode: 'curve', curve: v || null, ...rest })) build(); else sel.value = cur;
      },
    });
    sel.dataset.role = 'curve-choice';
    const firstNow = h('b', { class: 'tnum', 'data-role': 'curve-now' });
    const others = moreCurves({
      first: cur || null, more,
      // An unsaved curve would be lost when the settings are built again: asked about first.
      onChange: async (ids) => {
        if ((curveDirty() || sharedEd?.busy()) && !(await discardOk())) return;
        if (await save({ mode: 'curve', curves: ids.length ? ids : null })) build();
      },
    });
    liveCurves = () => others.live((store.fans?.channels || []).find((x) => chanKey(x) === chanKey(c))?.curves, firstNow);
    liveCurves();
    return [
      h('div', { class: 'opt-line' }, h('span', { class: 'lab' }, tr('mode.curve')), h('div', { class: 'ctl' }, sel, firstNow,
        infoTip(tr('curveChoiceHelp'), tr('aboutCurveChoice')),
        cur && fanCurve(cur) ? h('a', { class: 'fan-curve-link', href: `#/cooling/curves/${enc(cur)}` }, tr('openCurve')) : null)),
      others.el.hidden ? null : h('div', { class: 'opt-line' }, h('span', { class: 'lab' }, more.length ? tr('alsoCurves') : ''), h('div', { class: 'ctl' }, others.el)),
    ].filter(Boolean);
  }

  /** Makes a shared curve from this channel's own, which then follows it. */
  async function shareThis(/** @type {string[]} */ more) {
    const base = cfg();
    const body = {
      name: chanName(c), sensors: [base.sensor || defaultSensor(c), ...(base.sensors || [])].filter(Boolean), combine: base.combine || 'max',
      points: base.points, smooth: base.smooth !== false, hysteresis: num(base.hysteresis, 2), response_s: num(base.response_s, 2),
      // (Named here it would follow this curve alone.)
      channels: more.length ? [] : [{ device: c.device, channel: c.channel }],
    };
    try {
      const res = await api.post('/api/fans/curves', body);
      if (more.length) await putFan(c, { mode: 'curve', curve: res.id });
      await loadFans(true).catch(() => {});
      c = (store.fans?.channels || []).find((x) => chanKey(x) === chanKey(c)) || c;
      toast(tr('shared', { name: res?.name || body.name }), { kind: 'ok', timeout: 3200 });
      build();
    } catch (e) { reportError(e, tr('shareFailed', { name: chanName(c) })); }
  }

  /** The shared curve this channel follows, editable (for every follower). */
  function sharedPanel() {
    const cv = fanCurve(cfg().curve);
    if (!cv) return note(tr('sharedGone'), 'bad');
    const others = (cv.channels || []).filter((x) => !(x.device === c.device && x.channel === c.channel)).length;
    sharedEd = sharedCurveEditor(cv, { channels: false, onDone: () => { c = (store.fans?.channels || []).find((x) => chanKey(x) === chanKey(c)) || c; build(); } });
    return h('div', { class: 'curve-panel' },
      others ? h('p', { class: 'help' }, tr('othersFollow', { n: others, name: cv.name })) : null,
      sharedEd.el);
  }

  /**
   * The chosen preset's curve, drawn large with where the channel runs now on it
   * (the temperature it follows and its duty): to read, not to edit. A preset is
   * changed by picking another; an own curve starts from one in Curve mode.
   */
  const previewSlot = h('div', { class: 'preset-preview' });
  function drawPreview() {
    previewEd?.destroy();
    previewEd = null;
    const p = fanPresets(c.kind).find((x) => x.id === cfg().preset);
    if (!p || !Array.isArray(p.points) || p.points.length < 2) { fill(previewSlot); return; }
    const [first, ...more] = presetSensorsOf(c, cfg().sensor || defaultSensor(c));
    const st = { sensor: first, sensors: more, combine: cfg().combine || 'max' };
    const ax = curveAxis([st.sensor].filter(Boolean), p.points);
    previewEd = curveEditor({
      points: p.points, smooth: true, readOnly: true, tall: true, limits: curveLimits(), speed: curveSpeed(), kind: c.kind, range: ax.range, axis: ax.title, unit: ax.unit,
      live: () => {
        const cur = (store.fans?.channels || []).find((x) => chanKey(x) === chanKey(c)) || c;
        const lv = store.fanLive.get(chanKey(c));
        const temp = typeof cur.temp === 'number' ? cur.temp : combinedValue(st);
        if (typeof temp !== 'number') return null;
        return { temp, duty: lv?.duty ?? cur.duty ?? undefined, rpm: lv?.rpm ?? cur.rpm ?? undefined };
      },
    });
    fill(previewSlot, previewEd.el);
  }

  function presetCards() {
    const list = fanPresets(c.kind);
    const wrap = h('div', { class: 'preset-cards', role: 'radiogroup', 'aria-label': tr('mode.preset') });
    const name = uid('pre');
    for (const p of list) {
      const input = h('input', { type: 'radio', name, value: p.id, checked: c.config?.preset === p.id });
      input.addEventListener('change', async () => {
        if (!input.checked) return;
        if (!(await save({ mode: 'preset', preset: p.id, ...c.config?.sensor ? {} : { sensor: defaultSensor(c) } }))) build(); else drawPreview();
      });
      const pts = [...(p.points || [])].sort((a, b) => a[0] - b[0]);
      const flat = pts.length && pts.every((q) => q[1] === pts[0][1]);
      const words = presetWords(p);
      const desc = words.description || (!pts.length ? '' : flat ? tr('presetAlways', { duty: Math.round(pts[0][1]) })
        : tr('presetRange', { low: Math.round(pts[0][1]), from: Math.round(pts[0][0]), high: Math.round(pts.at(-1)[1]), to: Math.round(pts.at(-1)[0]) }));
      wrap.append(h('label', { class: 'preset-card' }, input, curveGlyph(p.points), h('span', { class: 'pc-name' }, words.name), h('span', { class: 'pc-desc' }, desc)));
    }
    if (!list.length) wrap.append(h('p', { class: 'help' }, tr('noPresets')));
    return wrap;
  }

  function sensorSelect(value, onChange, { preset = false } = {}) {
    const sensors = (store.fans?.sensors || []).filter((s) => !preset || s.presets !== false);
    const sel = selectInput({
      label: tr('sensor'), value,
      options: sensors.map((s) => ({ value: s.id, label: `${sourceName(s.name)}${typeof s.value === 'number' ? `, ${fmtValue(s.value, s.unit)} ${s.unit || ''}` : ''}` })),
      onChange,
    });
    if (!sensors.length) { sel.disabled = true; fill(sel, h('option', {}, tr('noTempSensors'))); }
    return sel;
  }

  /**
   * More sensors for the same curve, and how they combine (the hottest by default):
   * so one curve can follow both the CPU and the graphics card. `st` holds
   * `sensor`, `sensors` and `combine`; `changed` runs after every change.
   */
  function moreSensors(st, changed, { preset = false } = {}) {
    const wrap = h('div', { class: 'inline more-sensors' });
    const render = () => {
      if (!Array.isArray(st.sensors)) st.sensors = [];
      const chosen = new Set([st.sensor, ...st.sensors]);
      const all = (store.fans?.sensors || []).filter((s) => !preset || s.presets !== false);
      const add = selectInput({
        label: tr('addSensor'), value: '',
        options: [{ value: '', label: st.sensors.length ? tr('addAnotherOption') : tr('addSensorOption') },
          ...all.filter((x) => !chosen.has(x.id)).map((x) => ({ value: x.id, label: `${sourceName(x.name)}${typeof x.value === 'number' ? `, ${fmtValue(x.value, x.unit)} ${x.unit || ''}` : ''}` }))],
        onChange: (v) => { if (v) { st.sensors.push(v); changed(); render(); } },
      });
      fill(wrap,
        st.sensors.map((id, i) => h('span', { class: 'sensor-chip' }, fanSensor(id)?.name || id,
          iconBtn('x', tr('removeSensor', { name: fanSensor(id)?.name || id }), () => { st.sensors.splice(i, 1); changed(); render(); }, { class: 'sm' }))),
        st.sensors.length < CURVE_LIMITS.sensors - 1 ? add : null,
        st.sensors.length ? segmented({
          label: tr('combine'), value: st.combine || 'max', cls: 'sm',
          options: [{ value: 'max', label: tr('hottest'), title: tr('hottestDrives') }, { value: 'average', label: tr('average'), title: tr('averageDrives') }],
          onChange: (v) => { st.combine = v; changed(); },
        }) : null);
    };
    render();
    return wrap;
  }

  /** The curve's input now: its sensors combined, as the service does. */
  function combinedValue(st) {
    const vals = [st.sensor, ...(st.sensors || [])].map((id) => fanSensor(id)?.value).filter((v) => typeof v === 'number');
    if (!vals.length) return undefined;
    return st.combine === 'average' ? vals.reduce((a, b) => a + b, 0) / vals.length : Math.max(...vals);
  }

  /**
   * Says so when a sensor of the curve has no value: with none left (or when the service
   * says so) the channel runs at its fallback speed, else it follows its other sensors.
   * `st` holds `sensor` and `sensors`; `sync` runs again after they change.
   */
  function sensorHint(st) {
    const el = h('p', { class: 'help warn-text sensor-hint' });
    const sync = () => {
      const chosen = [st.sensor, ...(st.sensors || [])].filter(Boolean);
      const lost = chosen.filter((id) => typeof fanSensor(id)?.value !== 'number');
      const all = liveOf(c).state === 'fallback' || lost.length === chosen.length;
      el.hidden = !lost.length && liveOf(c).state !== 'fallback';
      el.textContent = all
        ? tr('noSensorValue', { duty: Math.round(num(cfg().fallback_duty, 100)) })
        : tr('someSensorsLost', { names: formatList(lost.map((id) => sourceName(fanSensor(id)?.name || id))) });
    };
    sync();
    return { el, sync };
  }

  /** A preset's sensors, as they run: a coolant the own curve follows isn't among them, nor offered. */
  function sensorRow() {
    const [first, ...more] = presetSensorsOf(c, c.config?.sensor || defaultSensor(c));
    const st = { sensor: first, sensors: more, combine: c.config?.combine || 'max' };
    const hint = sensorHint(st);
    const saveMore = debounce(() => save({ sensors: st.sensors.length ? st.sensors : null, combine: st.sensors.length ? st.combine : null }), 300);
    return h('div', { class: 'opt-line' }, h('span', { class: 'lab' }, tr('sensors')),
      h('div', { class: 'ctl wide' }, sensorSelect(st.sensor, async (v) => { st.sensor = v; hint.sync(); if (await save({ sensor: v })) drawPreview(); }, { preset: true }), moreSensors(st, () => { hint.sync(); saveMore(); }, { preset: true }), hint.el));
  }

  function fixedRow() {
    const max = num(lim.max_duty, 100);
    const send = debounce(() => { sendFixedNow(); }, 400);
    fixedSend = send;
    const m = rpmOf();
    const duty = clamp(num(c.config?.duty, 60), floor, max);
    const f = m
      ? fader({
        value: shown(duty), min: shown(floor), max: shown(max), step: 10, unit: 'rpm', label: tr('speedOf', { name: chanName(c) }),
        onInput: (v) => { fixedDuty = clamp(read(v), floor, max); send(); },
        // One the fan can't turn at becomes the closest it can.
        onCommit: (v) => f.set(shown(read(v))),
      })
      : fader({ value: duty, min: floor, max, step: 1, unit: '%', label: tr('speedOf', { name: chanName(c) }), onInput: (v) => { fixedDuty = Math.round(v); send(); } });
    return h('div', { class: 'opt-line' }, h('span', { class: 'lab' }, tr('speed')), h('div', { class: 'ctl wide' }, f.el,
      unitChoice(async () => { await sendFixedNow(); build(); }),
      floor ? h('span', { class: 'help' }, tr(c.kind === 'pump' ? 'pumpFloor' : 'lowestSpeed', { floor })) : null));
  }

  function curvePanel() {
    const base = cfg();
    draft = {
      points: clone(Array.isArray(base.points) && base.points.length >= 2 ? base.points : [[30, 30], [60, 55], [80, 100]]),
      sensor: base.sensor || defaultSensor(c),
      sensors: moreSensorsOf(base),
      combine: base.combine || 'max',
      smooth: base.smooth !== false,
      hysteresis: num(base.hysteresis, 2),
      response_s: num(base.response_s, 2),
    };
    const saved = JSON.stringify(draft);
    draftSaved = saved;
    const applyBtn = btn(tr('apply'), () => apply(), { primary: true, sm: true, disabled: true });
    // Revert builds the panel again from what is saved, so every control (the sensors,
    // response, hysteresis, shape) shows it and edits after it go to the new draft.
    const revertBtn = btn(tr('revert'), () => { build(); main.querySelector('[data-role="curve-choice"]')?.focus(); }, { sm: true, icon: 'undo', disabled: true });
    const dirtyText = h('span', { class: 'help' });
    const sync = () => {
      const dirty = JSON.stringify(draft) !== saved;
      applyBtn.disabled = !dirty;
      revertBtn.disabled = !dirty;
      dirtyText.textContent = dirty ? tr('notApplied') : '';
    };
    const sHint = sensorHint(draft);
    const sensorSel = sensorSelect(draft.sensor, (v) => { draft.sensor = v; sHint.sync(); sync(); rebuild(); });
    const smoothSeg = segmented({ label: tr('shape'), value: draft.smooth ? 'smooth' : 'straight', cls: 'sm', options: [{ value: 'smooth', label: tr('smooth') }, { value: 'straight', label: tr('straight') }], onChange: (v) => { draft.smooth = v === 'smooth'; editor.setSmooth(draft.smooth); sync(); } });
    const startFrom = h('div', { class: 'inline start-from' }, h('span', { class: 'help' }, tr('startFrom')),
      fanPresets(c.kind).map((p) => btn(presetWords(p).name, () => editor.set(clone(p.points)), { sm: true, ghost: true })));
    const sensor = () => fanSensor(draft.sensor);
    const axis = () => curveAxis([draft.sensor, ...draft.sensors].filter(Boolean), draft.points);
    const makeEditor = () => curveEditor({
      points: draft.points, smooth: draft.smooth, limits: curveLimits(), speed: curveSpeed(), kind: c.kind, tall: true,
      range: axis().range,
      axis: axis().title,
      unit: sensor()?.unit || '°C',
      live: () => {
        // The operating point: the temperature the controller used and the duty it runs at,
        // while the draft is what runs; otherwise where the sensor is now on the draft.
        const cur = (store.fans?.channels || []).find((x) => chanKey(x) === chanKey(c)) || c;
        const lv = store.fanLive.get(chanKey(c));
        const same = draft.sensor === cur.config?.sensor && JSON.stringify(draft.sensors) === JSON.stringify(moreSensorsOf(cur.config)) && draft.combine === (cur.config?.combine || 'max') && cur.config?.mode === 'curve' && JSON.stringify(draft.points.map((q) => q.map(Number))) === JSON.stringify((cur.config?.points || []).map((q) => q.map(Number))) && !!draft.smooth === !!cur.config?.smooth;
        // With more curves beside it: what this one asks for, and the speed only while it leads.
        const own = Array.isArray(cur.curves) && cur.curves.length > 1 ? cur.curves[0] : null;
        const leads = !own || leadingCurve(cur.curves) === 0;
        const used = own ? own.temp : cur.temp;
        const temp = same && typeof used === 'number' ? used : combinedValue(draft);
        if (typeof temp !== 'number') return null;
        return { temp, duty: same ? (own?.duty ?? lv?.duty ?? cur.duty ?? undefined) : undefined, rpm: same && leads ? (lv?.rpm ?? cur.rpm ?? undefined) : undefined };
      },
      onChange: (pts) => { draft.points = pts; sync(); },
    });
    editor = makeEditor();
    loadDayHigh([draft.sensor], () => rebuild());
    const hystUnit = h('span', { class: 'unit' }, sensor()?.unit || '°C');
    // Another sensor or unit draws it again, its axis and the hysteresis' unit
    // included, with the edits not applied yet.
    function rebuild() {
      const old = editor;
      editor = makeEditor();
      old.el.replaceWith(editor.el);
      old.destroy();
      hystUnit.textContent = sensor()?.unit || '°C';
      hystIn.setAttribute('aria-label', tr('hysteresisIn', { unit: hystUnit.textContent }));
      loadDayHigh([draft.sensor], () => rebuild());
    }
    const unitPick = unitChoice(() => { rebuild(); buildAdvanced(); });
    const respIn = numberInput({ value: draft.response_s, min: 0, max: CURVE_LIMITS.response_s, step: 0.5, label: tr('responseSeconds'), width: '72px', onChange: (v) => { draft.response_s = v; sync(); } });
    const hystIn = numberInput({ value: draft.hysteresis, min: 0, max: CURVE_LIMITS.hysteresis, step: 0.5, label: tr('hysteresisIn', { unit: sensor()?.unit || '°C' }), width: '72px', onChange: (v) => { draft.hysteresis = v; sync(); } });
    const scope = selectInput({ label: tr('applyTo'), value: 'this', options: [{ value: 'this', label: tr('applyThis') }, { value: 'device', label: tr('applyDevice') }, { value: 'all', label: tr('applyAll') }], onChange: () => {} });
    async function apply() {
      const others = scope.value === 'this' ? [] : (store.fans?.channels || []).filter((x) => x.kind !== 'pump' && chanKey(x) !== chanKey(c) && (scope.value === 'all' || x.device === c.device));
      // Fans that follow a shared curve keep it: changing that curve is for its own editor.
      const followers = others.filter((x) => x.config?.mode === 'curve' && x.config?.curve);
      const targets = [c, ...others.filter((x) => !followers.includes(x))];
      if (!(await confirmTakeOver(targets, tr('applyToo')))) return;
      await busy(applyBtn, async () => {
        let ok = 0;
        for (const t of targets) {
          // Its own curve (curve: null), so one that once followed a shared curve doesn't again.
          const next = { mode: 'curve', curve: null, ...t !== c && t.config?.mode !== 'curve' && t.config?.curves ? { curves: null } : {}, points: draft.points, sensor: draft.sensor, sensors: draft.sensors.length ? draft.sensors : null, combine: draft.sensors.length ? draft.combine : null, smooth: draft.smooth, hysteresis: draft.hysteresis, response_s: draft.response_s };
          try { const fresh = await putFan(t, next); if (chanKey(t) === chanKey(c)) c = fresh; ok++; } catch (e) { reportError(e, tr('applyFailed', { name: chanName(t) })); }
        }
        const skipped = followers.length ? `; ${tr('keptShared', { n: followers.length })}` : '';
        if (ok) toast(tr('appliedTo', { n: ok }) + skipped, { kind: 'ok', timeout: skipped ? 4000 : 2000 });
        build();
      }, tr('applying'));
    }
    return h('div', { class: 'curve-panel' },
      h('div', { class: 'curve-top' },
        h('label', { class: 'inline' }, h('span', { class: 'lab' }, tr('sensor')), sensorSel),
        moreSensors(draft, () => { sHint.sync(); sync(); rebuild(); }),
        h('div', { class: 'inline' }, h('span', { class: 'lab' }, tr('shape')), smoothSeg),
        unitPick ? h('div', { class: 'inline' }, h('span', { class: 'lab' }, tr('unit')), unitPick) : null,
        startFrom),
      sHint.el,
      editor.el,
      h('div', { class: 'curve-bottom' },
        h('label', { class: 'inline' }, h('span', { class: 'lab' }, tr('response')), respIn, h('span', { class: 'unit' }, 's')),
        h('label', { class: 'inline' }, h('span', { class: 'lab' }, tr('hysteresis')), hystIn, hystUnit, infoTip(tr('hysteresisTip'))),
        h('label', { class: 'inline' }, h('span', { class: 'lab' }, tr('applyTo')), scope),
        h('div', { class: 'inline push' }, dirtyText, revertBtn, applyBtn,
          infoTip(tr('dragHelp'), tr('aboutDrag')))));
  }

  /** The hub's own choice of what a port drives (`<channel>_drives`), where it has one. */
  function hubDrives() {
    const opts = findDevice(c.device)?.options;
    return Array.isArray(opts) ? opts.find((/** @type {any} */ o) => o?.key === `${c.channel}_drives`) || null : null;
  }

  /**
   * "Connected here: Fan | Pump": the hub's own choice where it has one (the same
   * words, one truth), else the channel's own setting. A header the board names a
   * pump's stays one.
   */
  function connectedRow() {
    const hub = hubDrives();
    const fixed = !hub && !!c.pump_header;
    const value = hub ? (hub.value === 'Pump' ? 'pump' : 'fan') : fixed ? 'pump' : (c.config?.connected || (c.kind === 'pump' ? 'pump' : 'fan'));
    const seg = segmented({
      label: tr('connected'), value, cls: 'sm',
      options: [{ value: 'fan', label: tr('connectedFan'), disabled: fixed }, { value: 'pump', label: tr('connectedPump') }],
      onChange: async (v) => {
        if (hub) {
          try {
            await patchDevice(c.device, { options: { [hub.key]: v === 'pump' ? 'Pump' : 'Fan' } });
            await loadDevices(true).catch(() => {});
            await loadFans(true).catch(() => {});
          } catch (e) { reportError(e, tr('changeFailed', { name: chanName(c) })); seg.set(value); }
        } else if (!(await save({ connected: v }))) seg.set(value);
      },
    });
    seg.dataset.role = 'connected';
    return h('div', { class: 'opt-line' }, h('span', { class: 'lab' }, tr('connected')),
      h('div', { class: 'ctl' }, seg, infoTip(fixed ? tr('pumpHeader') : tr('connectedHelp'))));
  }

  function buildAdvanced() {
    const body = h('div', { class: 'more-body opt-list' });
    fill(adv, h('summary', {}, icon('chev'), h('span', {}, tr('advanced')), h('span', { class: 'fan-adv-line' }, advancedLine())), body);
    body.append(byProfile.control);
    const base = cfg();
    // A name that says pump sets "Connected here" too, unless it was chosen.
    const named = (/** @type {string} */ v) => (!base.connected && !hubDrives() && namesAPump(v) ? { connected: 'pump' } : {});
    const label = textInput({ value: base.label || c.label || '', placeholder: sensorName(c.name || '') || tr('name'), label: tr('name'), maxlength: 40, onChange: (v) => save({ label: v.trim() || null, ...named(v) }).then((ok) => ok && named(v).connected && build()) });
    body.append(h('div', { class: 'opt-line' }, h('span', { class: 'lab' }, tr('name')), h('div', { class: 'ctl' }, label, h('span', { class: 'help' }, tr('nameExample')))));
    if (!gpu) body.append(connectedRow());
    if (mode === 'preset' || mode === 'curve') {
      const fb = numberInput({ value: num(base.fallback_duty, c.kind === 'pump' ? 100 : 70), min: floor, max: 100, step: 1, int: true, width: '72px', label: tr('fallbackLabel'), onChange: (v) => save({ fallback_duty: v }) });
      body.append(h('div', { class: 'opt-line' }, h('span', { class: 'lab' }, tr('fallback')), h('div', { class: 'ctl' }, fb, h('span', { class: 'unit' }, '%'))));
    }
    const exit = exitOf(c, base);
    if (mode !== 'unmanaged' && !gpu && exits && exit.fixed) {
      // Its driver always leaves it at full speed: the value only, nothing to choose or send.
      body.append(h('div', { class: 'opt-line' }, h('span', { class: 'lab' }, tr('onExit')),
        h('div', { class: 'ctl' }, h('span', { 'data-role': 'exit-fixed' }, String(exit.duty)), h('span', { class: 'unit' }, '%'), infoTip(tr('exitFixedHelp')))));
    } else if (mode !== 'unmanaged' && !gpu && exits) {
      const exitDuty = numberInput({ value: exit.duty, min: floor, max: 100, step: 1, int: true, width: '72px', label: tr('exitLabel'), onChange: (v) => save({ on_exit: 'duty', exit_duty: v }) });
      const onExit = exit.on;
      const exitSeg = segmented({
        label: tr('onExit'), value: onExit, cls: 'sm',
        options: [...handBack ? [{ value: 'hardware', label: tr('handBack') }] : [], { value: 'keep', label: tr('keepSpeed') }, { value: 'duty', label: tr('setSpeed') }],
        onChange: (v) => { exitDuty.disabled = v !== 'duty'; save({ on_exit: v }); },
      });
      exitDuty.disabled = onExit !== 'duty';
      body.append(h('div', { class: 'opt-line' }, h('span', { class: 'lab' }, tr('onExit')), h('div', { class: 'ctl' }, exitSeg, exitDuty, h('span', { class: 'unit' }, '%'))));
    }
    if (GPU_SPEED_MODES.includes(mode)) body.append(skipRow());
    body.append(measuredRow());
  }

  /** The speeds the channel skips: up to four ranges, each saved as it is typed. */
  function skipRow() {
    const ctl = h('div', { class: 'ctl fan-skips' });
    const ranges = () => /** @type {number[][]} */ (Array.isArray(cfg().skip) ? cfg().skip : []);
    const put = async (/** @type {number[][]} */ next) => { await save({ skip: next.length ? next : null }); render(); };
    /** One end of a range typed: the other stays, and they swap when they cross. */
    const change = (/** @type {number} */ i, /** @type {0 | 1} */ end, /** @type {number} */ v) => {
      const next = ranges().map((r) => [...r]);
      next[i][end] = clamp(read(v), 0, 100);
      next[i].sort((a, b) => a - b);
      if (next[i][1] - next[i][0] < CURVE_LIMITS.skip_width) next[i] = [Math.min(next[i][0], 100 - CURVE_LIMITS.skip_width), Math.min(next[i][0], 100 - CURVE_LIMITS.skip_width) + CURVE_LIMITS.skip_width];
      put(next);
    };
    const field = (/** @type {number} */ i, /** @type {0 | 1} */ end) => numberInput({
      value: shown(ranges()[i][end]), min: 0, max: shown(100), step: rpmOf() ? 10 : 1, width: '72px',
      label: tr(end ? 'skipTo' : 'skipFrom', { name: chanName(c), unit: unitText() }), onChange: (v) => change(i, end, v),
    });
    const render = () => {
      const list = ranges();
      const now = store.fanLive.get(chanKey(c))?.duty ?? c.duty;
      const add = list.length < CURVE_LIMITS.skips ? btn(tr('addSkipOption'), () => {
        const r = newSkip(ranges(), typeof now === 'number' ? now : null);
        if (r) put([...ranges(), r].sort((a, b) => a[0] - b[0]));
      }, { sm: true, ghost: true }) : null;
      if (add) { add.setAttribute('aria-label', tr('addSkip')); add.dataset.role = 'add-skip'; }
      fill(ctl, list.map((r, i) => h('span', { class: 'fan-skip' }, field(i, 0), h('span', { 'aria-hidden': 'true' }, '–'), field(i, 1), h('span', { class: 'unit' }, unitText()),
        iconBtn('x', tr('dropSkip', { from: shown(r[0]), to: shown(r[1]), unit: unitText() }), () => put(ranges().filter((_, k) => k !== i)), { class: 'sm' }))),
      add, infoTip(tr('skipHelp'), tr('aboutSkip')));
    };
    render();
    return h('div', { class: 'opt-line' }, h('span', { class: 'lab' }, tr('skip')), ctl);
  }

  /** What a test run measured of the channel, whether it still fits, and the test itself. */
  function measuredRow() {
    const row = h('div', { class: 'opt-line' });
    let was = '';
    syncMeasured = (x) => {
      const key = JSON.stringify([x.measured || null, x.off || null, x.no_test || null]);
      if (key === was) return;
      was = key;
      const m = x.measured || null;
      row.hidden = !m && (x.no_test === 'no_rpm' || x.no_test === 'no_fans' || x.no_test === undefined);
      const again = btn(tr(m ? 'testAgain' : 'test'), () => testFans([x], x), { sm: true });
      again.dataset.role = 'fan-test';
      const forget = m ? btn(tr('forget'), async () => {
        try {
          await api.del(`/api/fans/${enc(c.device)}/${enc(c.channel)}/measured`);
          await loadFans(true).catch(() => {});
        } catch (e) { reportError(e, tr('forgetFailed', { name: chanName(c) })); }
      }, { sm: true, ghost: true }) : null;
      forget?.setAttribute('aria-label', tr('forgetNamed', { name: chanName(c) }));
      const date = m ? formatDate(new Date(num(m.at) * 1000), { dateStyle: 'medium' }) : '';
      fill(row, h('span', { class: 'lab' }, tr('measured')), h('div', { class: 'ctl' },
        m ? h('span', { class: 'fan-measured', title: tr('measuredOn', { date }), 'data-role': 'measured' }, m.fits ? measuredText(m) : tr('otherFans')) : null,
        m && x.off ? h('span', { class: 'help warn-text', title: tr('offTip') }, tr(x.off === 'slower' ? 'slower' : 'faster')) : null,
        again, forget, infoTip([tr('measuredHelp'), ...m ? [`${tr('measuredOn', { date })}.`] : [], ...m && x.off ? [tr('offTip')] : []], tr('aboutMeasured'))));
    };
    syncMeasured((store.fans?.channels || []).find((x) => chanKey(x) === chanKey(c)) || c);
    return row;
  }

  build();
  return {
    el,
    setMode,
    busy: () => saving || curveDirty() || !!sharedEd?.busy(),
    live() {
      editor?.redrawLive();
      previewEd?.redrawLive();
      sharedEd?.live();
      liveCurves();
      const line = adv.querySelector('.fan-adv-line');
      if (line) line.textContent = advancedLine();
      const cur = (store.fans?.channels || []).find((x) => chanKey(x) === chanKey(c));
      if (!cur) return;
      byProfile.update(cur);
      if (JSON.stringify(cur.measured || null) === JSON.stringify(c.measured || null)) { syncMeasured(cur); return; }
      // Measured now, or forgotten: speeds may be shown in rpm, or no longer.
      if (saving || curveDirty() || sharedEd?.busy()) return;
      c = { ...c, measured: cur.measured, no_test: cur.no_test, off: cur.off };
      const had = adv.contains(document.activeElement);
      build();
      if (had) /** @type {HTMLElement | null} */ (adv.querySelector('[data-role="fan-test"]'))?.focus();
    },
    destroy() { editor?.destroy(); sharedEd?.destroy(); previewEd?.destroy(); ctrl.abort(); el.remove(); },
  };
}

/* ─── Profiles: the running profile may set a channel over its mode ─── */

/**
 * The choice a profile's fields stand for in a channel's list: '' (the
 * channel's mode), `preset:<id>`, `fixed`, `curve:<id>` (`curve:` its own
 * curve), `hardware` or `unmanaged`.
 * @param {any} f
 */
function profileChoice(f) {
  if (!isObj(f)) return '';
  if (f.mode === 'preset') return `preset:${f.preset || ''}`;
  if (f.mode === 'curve') return `curve:${f.curve || ''}`;
  return typeof f.mode === 'string' ? f.mode : '';
}

/**
 * What the running profile sets for channel `c0` over its mode: the one place
 * to set it (`PUT /api/profiles/{name}/settings`; a profile's page shows it and
 * links here). Saved at once, as the rest of the channel. `control` is the
 * choice, which the channel puts in its Advanced part; `notice` is one line
 * above the mode, there only while the profile sets the channel (or sets a
 * deleted curve), with a button that calls `reveal` to open Advanced at it.
 * @param {any} c0
 * @param {() => void} reveal
 * @returns {{ notice: HTMLElement, control: HTMLElement, focus: () => void, update: (c: any) => void }}
 */
function profileRow(c0, reveal) {
  const notice = h('div', { class: 'fan-by-profile' });
  const control = h('div', { class: 'opt-line fan-profile-line' });
  let shown = '';
  let saving = false;
  /** @type {HTMLSelectElement | null} */
  let sel = null;

  function update(/** @type {any} */ c) {
    const running = typeof store.profile?.active === 'string' ? store.profile.active : '';
    const name = c.profile?.name || running;
    const key = JSON.stringify([c.profile || null, name, (store.fans?.curves || []).map((x) => [x.id, x.name])]);
    if (key === shown || saving) return;
    shown = key;
    if (!name) { fill(notice); fill(control); control.hidden = true; sel = null; return; }
    control.hidden = false;
    const f = isObj(c.profile?.config) ? c.profile.config : null;
    const choice = profileChoice(f);
    const gpu = c.gpu || null;
    const speedOff = !!gpu?.blocked;
    const handBack = c.limits?.can_hand_back !== false;
    const curves = Array.isArray(store.fans?.curves) ? store.fans.curves.filter((x) => isObj(x) && x.id) : [];
    const options = [{ value: '', label: tr('sameAsMode') }];
    for (const p of fanPresets(c.kind)) options.push({ value: `preset:${p.id}`, label: presetWords(p).name, disabled: speedOff });
    options.push({ value: 'fixed', label: tr('fixedSpeed'), disabled: speedOff });
    for (const cv of curves) options.push({ value: `curve:${cv.id}`, label: tr('curveOption', { name: cv.name }), disabled: speedOff });
    if (handBack || choice === 'hardware') options.push({ value: 'hardware', label: gpu ? tr('cardControl') : tr('hardwareControl') });
    if (choice === 'unmanaged') options.push({ value: 'unmanaged', label: tr('notManaged') });
    if (choice === 'curve:') options.push({ value: 'curve:', label: tr('ownCurve') });
    const lost = choice.startsWith('curve:') && choice !== 'curve:' && !curves.some((x) => `curve:${x.id}` === choice);
    if (lost) options.push({ value: choice, label: tr('deletedCurveMode') });
    sel = selectInput({
      options, value: choice, label: tr('whileProfileChoice', { channel: chanName(c), profile: name }), settle: null,
      onChange: (v) => save(c, name, v, null),
    });
    sel.dataset.role = 'profile-choice';
    const lim = c.limits || {};
    const min = c.kind === 'pump' ? num(lim.floor, num(lim.min_duty, 0)) : num(lim.min_duty, 0);
    const duty = choice === 'fixed' ? numberInput({
      value: Math.round(num(f?.duty, 60)), min, max: num(lim.max_duty, 100), step: 1, int: true, width: '72px',
      label: tr('whileProfileSpeed', { channel: chanName(c), profile: name }),
      onChange: (v) => save(c, name, 'fixed', v),
    }) : null;
    // More curves beside the profile's own choice of one.
    const beside = choice.startsWith('curve:') && !lost ? moreCurves({
      first: choice.slice(6) || null, more: /** @type {string[]} */ (followedCurves(f || {}).slice(1)),
      onChange: (ids) => save(c, name, choice, null, ids),
    }).el : null;
    fill(control, h('span', { class: 'lab' }, tr('whileProfile', { profile: name })),
      h('div', { class: 'ctl' }, sel, beside, duty, duty ? h('span', { class: 'unit' }, '%') : null,
        infoTip(tr('whileProfileHelp', { profile: name }), tr('aboutProfileNamed', { profile: name }))));
    const show = btn(tr('change'), () => reveal(), { sm: true, ghost: true });
    show.dataset.role = 'profile-show';
    fill(notice, c.profile?.lost || lost
      ? note([h('span', {}, tr('profileLostMode', { profile: name })), show], 'warn', 'profiles')
      : choice
        ? note([h('span', {}, tr('profileSets', { profile: name, mode: fanModeText({ ...c, config: f }) })), show], 'info', 'profiles')
        : null);
  }

  /**
   * Sets choice `v` for the channel in profile `name` (`duty` for Fixed speed):
   * the profile's other channels and its graphics cards stay as they are.
   * `more`: only the curves beside the one it names already.
   */
  async function save(/** @type {any} */ c, /** @type {string} */ name, /** @type {string} */ v, /** @type {number | null} */ duty, /** @type {string[] | null} */ more = null) {
    saving = true;
    try {
      const s = await api.get(`/api/profiles/${enc(name)}/settings`);
      const fans = isObj(s?.fans) ? clone(s.fans) : {};
      const chans = (fans[c.device] ||= {});
      if (!v) delete chans[c.channel];
      else if (v === 'fixed') chans[c.channel] = { mode: 'fixed', duty: Math.round(duty ?? num(chans[c.channel]?.duty, num(c.duty, 60))) };
      else if (v.startsWith('preset:')) chans[c.channel] = { mode: 'preset', preset: v.slice(7) };
      else if (more) chans[c.channel] = { ...chans[c.channel], curves: more.length ? more : null };
      else if (v.startsWith('curve:')) chans[c.channel] = v === 'curve:' ? { mode: 'curve' } : { mode: 'curve', curve: v.slice(6) };
      else chans[c.channel] = { mode: v };
      if (!Object.keys(chans).length) delete fans[c.device];
      await api.put(`/api/profiles/${enc(name)}/settings`, { fans });
      toast(tr(v ? 'setInProfile' : 'modeInProfile', { channel: chanName(c), profile: name }), { kind: 'ok', timeout: 2000 });
    } catch (e) {
      reportError(e, tr('profileFailed', { profile: name }));
    } finally {
      saving = false;
    }
    shown = '';
    await loadFans(true).catch(() => {});
    update((store.fans?.channels || []).find((x) => chanKey(x) === chanKey(c)) || c);
  }

  update(c0);
  return { notice, control, update, focus: () => sel?.focus() };
}

/* ═════════════════════════════ The page (Lit) ═════════════════════════════ */

/** The parts the safety sets a limit for: key and name. */
const SAFETY_LIMITS = [
  ['cpu_critical', 'CPU'],
  ['gpu_critical', tr('graphicsCard')],
  ['coolant_critical', tr('safety.coolant')],
];

/** The address of a channel on the Cooling page. @param {{ device: string, channel: string }} c */
export const coolingHref = (c) => `#/cooling/${enc(c.device)}/${enc(c.channel)}`;

/**
 * What an address of the page shows: its tab, the channel or curve open, and
 * whether the fan safety's dialog is open over the fans (`#/cooling/safety`).
 * @param {string[]} rest
 * @returns {{ tab: 'fans' | 'curves', key: string, device: string, curve: string, safety: boolean }}
 */
function viewOf(rest) {
  const [a = '', b = ''] = rest;
  if (a === 'curves') return { tab: 'curves', key: '', device: '', curve: b, safety: false };
  if (a === 'safety') return { tab: 'fans', key: '', device: '', curve: '', safety: true };
  return { tab: 'fans', key: a && b ? `${a}/${b}` : '', device: a && !b ? a : '', curve: '', safety: false };
}

/** The address of a view. @param {ReturnType<typeof viewOf>} v */
function hrefOf(v) {
  if (v.tab === 'curves') return `#/cooling/curves${v.curve ? `/${enc(v.curve)}` : ''}`;
  if (v.safety) return '#/cooling/safety';
  if (v.key) { const at = v.key.indexOf('/'); return `#/cooling/${enc(v.key.slice(0, at))}/${enc(v.key.slice(at + 1))}`; }
  return v.device ? `#/cooling/${enc(v.device)}` : '#/cooling';
}

/** The config that runs now: the channel's own, or what the running profile sets over it. */
const runningConfig = (c) => ({ ...(c.config || {}), ...(isObj(c.profile?.config) ? c.profile.config : {}) });

/**
 * The curves a channel follows now, the leading one marked: each with its sensors, how
 * they combine, its points, and its input while the service says it.
 * @param {any} c
 */
function curvesOf(c) {
  const cfg = runningConfig(c);
  const ids = followedCurves(cfg);
  const lead = leadingCurve(c.curves);
  return ids.map((id, i) => {
    const cv = id ? fanCurve(id) : null;
    const own = [...new Set([cfg.sensor || defaultSensor(c), ...(cfg.sensors || [])].filter(Boolean))];
    return {
      id, name: curveName(id), lead: ids.length < 2 || i === lead,
      sensors: id ? [...(cv?.sensors || [])] : own, combine: (id ? cv?.combine : cfg.combine) || 'max', points: id ? cv?.points : cfg.points,
      temp: ids.length > 1 ? c.curves?.[i]?.temp : c.temp,
    };
  });
}

/** The sensors a channel follows now (of several curves, the leading one's; none when it doesn't follow one). */
function followedSensors(c) {
  const cfg = runningConfig(c);
  if (cfg.mode === 'curve') return curvesOf(c).find((x) => x.lead)?.sensors || [];
  if (cfg.mode === 'preset') return presetSensorsOf(c, cfg.sensor || defaultSensor(c));
  return [];
}

/** How a channel's followed sensors combine. */
function followedCombine(c) {
  const cfg = runningConfig(c);
  return cfg.mode === 'curve' ? curvesOf(c).find((x) => x.lead)?.combine || 'max' : cfg.combine || 'max';
}

/** A channel's facts: its fans, its lowest speed, whether it stops, what happens when Candela stops. */
function channelFacts(c) {
  const lim = c.limits || {};
  const gpu = c.gpu;
  if (gpu) {
    return [
      tr('fact.gpuSpeeds', { min: gpu.min, max: gpu.max }),
      gpu.min > 0 ? tr('fact.gpuStops') : null,
      tr('fact.gpuBack'),
    ].filter(Boolean);
  }
  return [
    c.kind === 'pump' ? null : num(c.fans) >= 1 ? tr('fact.fans', { n: num(c.fans) }) : null,
    lim.min_duty != null ? tr('fact.lowest', { duty: lim.min_duty }) : null,
    c.kind === 'pump' && lim.floor != null ? tr('fact.pumpMin', { floor: lim.floor }) : null,
    lim.can_stop === true ? tr('fact.canStop') : lim.can_stop === false ? tr('fact.neverStops') : null,
    lim.can_hand_back === false ? tr('fact.noHandBack') : null,
  ].filter(Boolean);
}

/** The device's name as the lists show it, numbered when two have the same. */
function deviceNames(groups) {
  const names = groups.map(([dev, chans]) => chans[0].gpu?.name || findDevice(dev)?.name || chans[0].device_name || dev);
  return numberSame(names);
}

/** Asks before unsaved work is dropped (another channel opens on a device's tab, where the address stays): true when there is none or the person agrees. */
async function discardOk() {
  const what = unsavedWork(null);
  if (!what.length) return true;
  return confirmDialog({ title: tr('discard'), message: tr('discardText', { what: formatList(what) }), confirm: tr('discardConfirm') });
}

/** The first letter in capitals. @param {string} s */
const sentence = (s) => (s ? s[0].toUpperCase() + s.slice(1) : s);

/**
 * The live readings of a channel: speed, duty and state.
 * @param {any} c
 */
function liveOf(c) {
  const lv = store.fanLive.get(chanKey(c));
  const rpm = lv?.rpm ?? c.rpm;
  const duty = lv?.duty ?? c.duty;
  return {
    rpm: c.has_rpm === false || typeof rpm !== 'number' ? null : rpm,
    duty: typeof duty === 'number' && Number.isFinite(duty) ? duty : null,
    state: lv?.state || c.state,
  };
}

/** The input of one of a channel's curves now: what the controller used, else its sensors combined. */
const inputNow = (x) => (typeof x.temp === 'number' ? x.temp : curveInputNow(x.sensors, x.combine));

/** The input a channel's curve (of several, the leading one) reads now. */
const followedNow = (c) => inputNow({ temp: c.temp, sensors: followedSensors(c), combine: followedCombine(c) });

/**
 * What the graph of a channel draws beside its speed: the input of each curve it
 * follows, each input once, at most three, all in the first one's unit (one axis).
 */
function trendInputs(c) {
  const cfg = runningConfig(c);
  const points = cfg.mode === 'preset' ? fanPresets(c.kind).find((p) => p.id === cfg.preset)?.points : cfg.points;
  const all = cfg.mode === 'curve' ? curvesOf(c) : [{ sensors: followedSensors(c), combine: followedCombine(c), points, temp: c.temp }];
  const unit = fanSensor(all[0]?.sensors[0])?.unit;
  const what = (/** @type {{ sensors: string[], combine: string }} */ x) => `${x.combine} ${x.sensors}`;
  return all.filter((x, i) => x.sensors.length && fanSensor(x.sensors[0])?.unit === unit && all.findIndex((y) => what(y) === what(x)) === i).slice(0, 3);
}

/**
 * Deletes a shared curve, once the user says so (the channels that follow it
 * are let go); true when it is gone.
 * @param {{ id: string, name: string, channels?: unknown[] }} curve
 */
async function deleteCurve(curve) {
  const users = Array.isArray(curve.channels) ? curve.channels : [];
  // Those that follow another curve too stay under control.
  const also = users.filter((/** @type {any} */ u) => {
    const c = (store.fans?.channels || []).find((x) => x.device === u.device && x.channel === u.channel);
    return c && followedCurves({ ...c.config, mode: 'curve' }).length > 1;
  }).length;
  const alone = users.length - also;
  const ok = await confirmDialog({
    title: tr('deleteTitle', { name: curve.name }),
    message: [alone ? tr('deleteFollowed', { n: alone }) : '', also ? tr('deleteAlso', { n: also }) : ''].filter(Boolean).join(' ') || tr('deleteUnused'),
    confirm: tr('delete'),
  });
  if (!ok) return false;
  try {
    await api.del(`/api/fans/curves/${enc(curve.id)}?release=true`);
    await loadFans(true).catch(() => {});
    toast(tr('deleted', { name: curve.name }), { kind: 'ok', timeout: 2000 });
    return true;
  } catch (e) {
    reportError(e, tr('deleteFailed', { name: curve.name }));
    return false;
  }
}

/** How far back a row's line of recent speeds reaches, in ms. */
const RECENT = 5 * 60 * 1000;

/** The choices of a channel's mode, as its row and its settings offer them. */
function modeOptions(c) {
  const mode = c.config?.mode || 'unmanaged';
  const handBack = c.limits?.can_hand_back !== false;
  const gpu = c.gpu || null;
  return FAN_MODES.filter(([v]) => handBack || v !== 'hardware' || mode === 'hardware').map(([v, label]) => ({
    value: v, label: gpu && v === 'hardware' ? tr('mode.card') : label,
    disabled: !!gpu?.blocked && GPU_SPEED_MODES.includes(v) && v !== mode,
  }));
}

/** Sets a channel's mode from its row, with what the mode needs; false when it couldn't be saved. */
async function changeMode(c, v) {
  if (v === 'preset' && !(await confirmNoTemperature([c]))) return false;
  const lim = c.limits || {};
  const floor = c.kind === 'pump' ? num(lim.floor, num(lim.min_duty, 0)) : num(lim.min_duty, 0);
  try {
    await putFan(c, modePatch(c.config || {}, v, { presets: fanPresets(c.kind), sensor: defaultSensor(c), duty: c.duty, floor, max: num(lim.max_duty, 100) }));
    return true;
  } catch (e) {
    reportError(e, tr('changeFailed', { name: chanName(c) }));
    return false;
  }
}

/** What the shell covers of the window at its top and its bottom (a phone's bars), in px. */
function viewInsets() {
  const box = (/** @type {string} */ sel) => {
    const r = document.querySelector(sel)?.getBoundingClientRect();
    return r && r.height ? r : null;
  };
  const bar = box('cd-tab-bar');
  return { top: Math.max(0, box('cd-top-bar')?.bottom ?? 0), bottom: bar ? Math.max(0, innerHeight - bar.top) : 0 };
}

/** Scrolling that moves the page smoothly, unless the person asked for less motion. */
const smooth = () => (matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth');

/**
 * <cd-cooling-fans>: every fan and pump channel as a row of a board, grouped
 * by device (the Cooling page's first tab), or a device's alone (`device`,
 * its Fans tab, without the device's name over them).
 *
 * A row says what the channel does now: its speed, the duty it is driven at,
 * its speed over the last five minutes, its mode (changed in place), and what
 * it runs on with that reading. It opens under itself, one at a time: the last
 * ten minutes of its speed and the temperature it follows in one graph, then
 * its settings for its mode (channelDetail(), h() code the element mounts) and
 * Advanced. On the page (`linked`) a row opens at its address (`selected`,
 * "device/channel"), and closing it goes back to `#/cooling`; on a device's tab
 * the address stays the device's, and a device with one channel shows it open.
 * The row clicked stays where it was in the window, and an open row's settings
 * scroll into view as far as they fit.
 */
class CdCoolingFans extends CdElement {
  static properties = {
    device: {},
    selected: {},
    linked: { type: Boolean },
    picked: { state: true },
  };

  /** The open channel's settings (h(), channelDetail()), mounted in its row. @type {any} */
  #detail = null;
  #detailKey = '';
  #detailShape = '';
  /** @type {AbortController | null} */
  #detailLife = null;
  /** The open channel's speed and temperature over ten minutes. @type {any} */
  #trend = null;
  /** The notes under a graphics card's head (root, administrator rights), kept from one render to the next. */
  #gpuNotes = new Map();
  /** Each row's speeds over the last minutes, by channel. @type {Map<string, Series>} */
  #recent = new Map();
  /** The channels whose last minutes were asked of the history. */
  #seeded = new Set();
  /** The row clicked to open or close, and where it was in the window then. @type {{ key: string, top: number, at: number } | null} */
  #anchor = null;
  /** The channel open at the last update. */
  #shownKey = '';

  constructor() {
    super();
    this.device = '';
    this.selected = '';
    this.linked = false;
    /** The channel open on a device's tab ('-': none, also for a device with one). */
    this.picked = '';
  }

  connectedCallback() {
    super.connectedCallback();
    const again = () => this.requestUpdate();
    for (const ev of ['fans', 'devices', 'profile', 'features', 'status']) on(ev, again, this.life);
    on('fans-live', () => { this.#pushLive(); this.requestUpdate(); this.#detail?.live(); }, this.life);
    this.life.addEventListener('abort', () => this.#dropDetail(), { once: true });
  }

  /** The channels shown. */
  get channels() {
    return (store.fans?.channels || []).filter((c) => !this.device || c.device === this.device);
  }

  /** Devices with fan settings whose fans aren't there: not found, or failed to open (`missing`). */
  get absent() {
    const all = Array.isArray(store.fans?.missing) ? store.fans.missing : [];
    return all.filter((/** @type {any} */ m) => isObj(m) && (!this.device || m.device === this.device));
  }

  /** Opens a missing device afresh: its own Reconnect, or a look for devices when it isn't found. @param {any} m @param {any} button */
  async #reconnect(m, button) {
    if (button) button.busy = true;
    try {
      const url = m.error ? `/api/devices/${enc(m.device)}/reconnect` : '/api/devices/rescan';
      await api.post(url, undefined, { timeout: LONG_TIMEOUT });
      await Promise.all([loadDevices(true).catch(() => {}), loadFans(true).catch(() => {})]);
    } catch (e) { reportError(e, tr('reconnectFailed', { name: m.device_name })); } finally { if (button) button.busy = false; }
  }

  /** Deletes a missing device's fan settings, once asked: the group and its alert go. @param {any} m @param {any} button */
  async #forget(m, button) {
    const name = m.device_name || m.device;
    const fans = formatList((Array.isArray(m.channels) ? m.channels : []).map((/** @type {any} */ c) => c.label || c.channel));
    if (!(await confirmDialog({ title: tr('forgetDevice', { name }), message: tr('forgetDeviceText', { fans }), confirm: tr('forget') }))) return;
    if (button) button.busy = true;
    try {
      await api.del(`/api/fans/${enc(m.device)}`);
      await loadFans(true).catch(() => {});
    } catch (e) { reportError(e, tr('forgetDeviceFailed', { name })); } finally { if (button) button.busy = false; }
  }

  /** A missing device's group: its saved fan names, "Not found" or its error, and Reconnect. @param {any} m @param {boolean} here */
  #absentGroup(m, here) {
    const channels = Array.isArray(m.channels) ? m.channels : [];
    return html`<section class="cool-group cool-absent" data-device=${m.device} data-role="absent">
      <div class="cool-group-head">
        <h2 class="cool-group-name">${litIcon('fan')}<span>${m.device_name || m.device}</span></h2>
        <span class="cool-locked">${litIcon('warn')}<span>${m.error ? deviceError(m.error) : tr('notFound')}</span></span>
        <cd-button small label=${tr('reconnect')} data-role="absent-reconnect" ?disabled=${!here}
          @click=${(/** @type {Event} */ e) => this.#reconnect(m, e.currentTarget)}></cd-button>
        ${here ? html`<cd-button small ghost label=${tr('forget')} data-role="absent-forget"
          @click=${(/** @type {Event} */ e) => this.#forget(m, e.currentTarget)}></cd-button>` : nothing}
      </div>
      <div class="cool-rows" role="list" aria-label=${m.device_name || m.device}>
        ${channels.map((/** @type {any} */ c) => html`<div class="cool-item cool-absent-item" role="listitem">${litIcon('fan')}<span>${c.label || c.channel}</span></div>`)}
      </div>
    </section>`;
  }

  /** The key of the channel open: the page's, or the one picked on a device's tab. */
  get openKey() {
    if (this.linked) return this.selected;
    const list = this.channels;
    if (list.some((c) => chanKey(c) === this.picked)) return this.picked;
    return list.length === 1 && this.picked !== '-' ? chanKey(list[0]) : '';
  }

  /** Unsaved changes in the open channel. */
  busy() {
    return !!this.#detail?.busy();
  }

  #dropDetail() {
    this.#detail?.destroy();
    this.#detailLife?.abort();
    this.#detail = null;
    this.#detailLife = null;
    this.#detailKey = '';
  }

  /** What a rebuild of the open channel's settings follows: changes made elsewhere. */
  #shapeOf(c) {
    return JSON.stringify([c.kind, c.config, c.name, c.label, c.profile || null, c.limits, c.gpu?.blocked || null, store.profile?.active || '',
      fanCurves().map((x) => [x.id, x.name, x.sensors])]);
  }

  /** Mounts the open channel's settings, or builds them again after a change made elsewhere. */
  #mount(c, slot) {
    const key = c ? chanKey(c) : '';
    if (!c || (this.#detail && this.#detailKey !== key)) this.#dropDetail();
    if (!c) return;
    const shape = this.#shapeOf(c);
    const mine = this.#detail && this.#detailKey === key;
    if (mine && shape !== this.#detailShape) {
      // Changed here (the focus is in it) or while something waits to be applied: it keeps itself up to date.
      if (this.#detail.busy() || this.#detail.el.contains(document.activeElement)) this.#detailShape = shape;
      else this.#dropDetail();
    }
    if (!this.#detail) {
      this.#detailLife = new AbortController();
      this.life.addEventListener('abort', () => this.#detailLife?.abort(), { once: true });
      // A graphics card whose speeds Candela may not set has no choice on its row: its settings keep theirs.
      this.#detail = channelDetail(c, this.#detailLife.signal, { modes: !!c.gpu?.blocked });
      this.#detailKey = key;
      this.#detailShape = shape;
    }
    if (slot && this.#detail.el.parentNode !== slot) slot.replaceChildren(this.#detail.el);
  }

  /** The open channel's ten minutes: from the history where it keeps them, then live. */
  #trendOf(c) {
    const inputs = trendInputs(c);
    const sig = `${chanKey(c)}|${inputs.map((x) => `${x.sensors.join(',')}/${x.combine}`).join('|')}`;
    if (this.#trend?.sig === sig) return this.#trend;
    const unit = fanSensor(inputs[0]?.sensors[0])?.unit || '°C';
    const labels = inputs.map((x) => curveSensorsText(x));
    // The temperature on the scale of the curve's own axis, so a steady reading looks steady.
    const range = curveAxis(inputs[0]?.sensors, inputs.flatMap((x) => x.points || [])).range;
    const t = {
      sig, key: chanKey(c), rpm: new Series(600), temps: inputs.map(() => new Series(600)), label: formatList(labels), follows: inputs.length > 0,
      series: /** @type {any[]} */ ([]),
    };
    const build = () => {
      t.series = [
        { key: 'rpm', label: tr('speed'), unit: 'rpm', digits: 0, data: t.rpm, color: 1 },
        ...t.temps.map((data, i) => ({ key: `temp${i || ''}`, label: labels[i], unit, digits: 1, data, color: i + 2, axis: 'right', range })),
      ];
    };
    build();
    this.#trend = t;
    // The service logs each channel's speed as `fan:<device>/<channel>`, and the sensors by their ids.
    const fan = `fan:${c.device}/${c.channel}`;
    // Every sensor of each input, combined per step as the service does (the hottest or the average).
    const names = [...new Set([fan, ...inputs.flatMap((x) => x.sensors)])];
    getHistory({ readings: names, from: '-10m', step: 2 }).then((a) => {
      if (this.#trend !== t || !Array.isArray(a?.t)) return;
      /** @type {Map<string, any[]>} */
      const got = new Map();
      for (const r of a.readings || []) {
        const values = r.v ?? r.avg;
        if (Array.isArray(values) && values.some((v) => typeof v === 'number')) got.set(r.name, values);
      }
      /** @param {Series} old @param {(k: number) => number|undefined} at */
      const merged = (old, at) => {
        const s = new Series(600);
        for (let k = 0; k < a.t.length; k++) { const v = at(k); if (typeof v === 'number') s.add(v, a.t[k]); }
        // The live values taken meanwhile come after.
        for (let k = 0; k < old.count; k++) if (old.time(k) > (a.latest_ms ?? 0)) s.add(old.at(k), old.time(k));
        s.version++;
        return s;
      };
      const rpm = got.get(fan);
      if (rpm) t.rpm = merged(t.rpm, (k) => rpm[k]);
      inputs.forEach((x, i) => {
        const cols = x.sensors.map((id) => got.get(id)).filter(Boolean);
        if (!cols.length) return;
        t.temps[i] = merged(t.temps[i], (k) => {
          const vals = cols.map((col) => col?.[k]).filter((v) => typeof v === 'number');
          if (!vals.length) return undefined;
          return x.combine === 'average' ? vals.reduce((p, q) => p + q, 0) / vals.length : Math.max(...vals);
        });
      });
      build();
      this.requestUpdate();
    }, () => { /* no history: the live values only */ });
    return t;
  }

  /** A row's speeds over the last minutes. @param {any} c */
  #recentOf(c) {
    const key = chanKey(c);
    let s = this.#recent.get(key);
    if (!s) { s = new Series(400); this.#recent.set(key, s); }
    return s;
  }

  /** The last minutes of the rows not asked for yet, from the history, in one request. @param {any[]} list */
  #seed(list) {
    const fresh = list.filter((c) => !this.#seeded.has(chanKey(c)));
    if (!fresh.length) return;
    for (const c of fresh) this.#seeded.add(chanKey(c));
    const names = fresh.map((c) => `fan:${c.device}/${c.channel}`);
    getHistory({ readings: names, from: `-${RECENT / 60000}m`, step: 2 }).then((a) => {
      if (!Array.isArray(a?.t)) return;
      for (const r of a.readings || []) {
        const values = r.v ?? r.avg;
        const c = fresh[names.indexOf(r.name)];
        if (!c || !Array.isArray(values)) continue;
        const old = this.#recentOf(c);
        const s = new Series(400);
        for (let k = 0; k < Math.min(a.t.length, values.length); k++) s.add(values[k], a.t[k]);
        for (let k = 0; k < old.count; k++) if (old.time(k) > (a.latest_ms ?? 0)) s.add(old.at(k), old.time(k));
        s.version++;
        this.#recent.set(chanKey(c), s);
      }
      this.requestUpdate();
    }, () => { /* no history: the live values only */ });
  }

  /** A second's values: every row's speed, and the open channel's graph. */
  #pushLive() {
    for (const c of this.channels) this.#recentOf(c).push(liveOf(c).rpm);
    const t = this.#trend;
    if (!t) return;
    const c = this.channels.find((x) => chanKey(x) === t.key);
    if (!c) return;
    t.rpm.push(liveOf(c).rpm);
    trendInputs(c).forEach((x, i) => t.temps[i]?.push(inputNow(x) ?? null));
  }

  /** The row of a channel. @param {string} key @returns {HTMLElement | null} */
  #rowEl(key) {
    return this.querySelector(`cd-channel-row[data-key="${CSS.escape(key)}"]`);
  }

  /** Opens a row (closing the one open), or closes it. */
  async #toggle(c) {
    const key = chanKey(c);
    const open = this.openKey === key;
    const row = this.#rowEl(key);
    this.#anchor = row ? { key, top: row.getBoundingClientRect().top, at: performance.now() } : null;
    if (this.linked) { location.hash = open ? '#/cooling' : coolingHref(c); return; }
    if (!open && this.busy() && !(await discardOk())) { this.#anchor = null; return; }
    this.picked = open ? '-' : key;
  }

  /**
   * After a row opened or closed: the row clicked stays where it was in the
   * window (a row open above it may have closed), and the one open shows as
   * much of itself as fits, its row staying in view. A row opened by its
   * address comes into view.
   */
  #place(key) {
    const a = this.#anchor && performance.now() - this.#anchor.at < 4000 ? this.#anchor : null;
    this.#anchor = null;
    if (a) {
      const row = this.#rowEl(a.key);
      if (row) window.scrollBy(0, row.getBoundingClientRect().top - a.top);
    }
    const item = key ? this.#rowEl(key)?.closest('.cool-item') : null;
    if (!item) return;
    const r = item.getBoundingClientRect();
    const { top, bottom } = viewInsets();
    const margin = 16;
    if (!a) {
      if (r.top < top || r.top > innerHeight - bottom - 96) window.scrollBy(0, r.top - top - margin);
      return;
    }
    const over = r.bottom + margin - (innerHeight - bottom);
    if (over > 0) window.scrollBy({ top: Math.min(over, r.top - top - margin), behavior: smooth() });
  }

  /** Sets a channel's mode from its row: through its settings while it is open (a speed still waiting goes first). */
  async #setMode(c, sel) {
    const was = c.config?.mode || 'unmanaged';
    if (!(await this.#pickMode(c, sel.value))) sel.value = was;
  }

  /** Sets a channel's mode (its row's select, its menu); false when it couldn't be saved. */
  async #pickMode(c, v) {
    if (v === (c.config?.mode || 'unmanaged')) return true;
    const ok = this.#detail && this.#detailKey === chanKey(c) ? await this.#detail.setMode(v) : await changeMode(c, v);
    this.requestUpdate();
    return ok;
  }

  /**
   * A channel's actions, for its row's context menu: open or close it, its
   * modes (as the row's select offers them), the curves it follows and its device.
   */
  #actions(c, open, here) {
    const mode = c.config?.mode || 'unmanaged';
    const cfg = runningConfig(c);
    const cvs = followedCurves(cfg).map((id) => (id ? fanCurve(id) : null)).filter(Boolean);
    const locked = !!c.gpu?.blocked;
    return {
      name: chanName(c),
      items: () => [
        { label: open ? tr('menu.close') : tr('menu.open'), icon: c.kind === 'pump' ? 'pump' : 'fan', run: () => { this.#toggle(c); } },
        { group: tr('menu.mode') },
        ...modeOptions(c).map((o) => ({ label: o.label, radio: true, checked: o.value === mode, disabled: o.disabled || locked || !here,
          run: () => { this.#pickMode(c, o.value); } })),
        ...(cvs.length || !this.device ? [{ separator: /** @type {true} */ (true) }] : []),
        ...cvs.map((cv) => ({ label: tr('menu.curve', { name: cv.name }), icon: 'pulse', href: `#/cooling/curves/${enc(cv.id)}` })),
        ...(this.device ? [] : c.gpu ? [{ label: tr('openPerformance'), icon: 'k-gpu', href: '#/performance' }]
          : [{ label: tr('menu.device'), icon: 'devices', href: deviceHref(c.device, 'fans') }]),
      ],
    };
  }

  /** The head of a device's group: its name, a link to its page; a graphics card's speeds that can't be set, and why. */
  #groupHead(dev, chans, name) {
    const gpu = chans[0].gpu;
    const head = this.device ? nothing : gpu
      ? html`<h2 class="cool-group-name"><a href="#/performance" title=${tr('openPerformance')}>${litIcon('k-gpu')}<span>${name}</span></a><span class="cool-group-kind">${tr('graphicsCard')}</span></h2>`
      : html`<h2 class="cool-group-name"><a href=${deviceHref(dev, 'fans')}>${litIcon(chans.some((c) => c.kind === 'pump') ? 'pump' : 'fan')}<span>${name}</span></a></h2>`;
    const locked = gpu?.blocked ? html`<p class="cool-locked"><span class="cool-locked-tag">${tr('locked')}</span>${this.#gpuNote(dev, gpu)}</p>` : nothing;
    return head === nothing && locked === nothing ? nothing : html`<div class="cool-group-head">${head}${locked}</div>`;
  }

  /** Why Candela can't set a card's speeds now (root, administrator rights), in one line, with the way to fix it where there is one. */
  #gpuNote(dev, g) {
    const sig = `${dev}|${g.blocked}|${!!g.needs_admin}`;
    let n = this.#gpuNotes.get(dev);
    if (!n || n.sig !== sig) {
      const msg = h('span', { class: 'cool-locked-msg' });
      const b = g.needs_admin ? adminButton(msg) : null;
      n = { sig, el: h('span', { class: 'cool-locked-why', title: b ? tr('adminText') : null }, h('span', {}, b ? tr('adminNeeded') : gpuSaid(g.blocked)), b, msg) };
      this.#gpuNotes.set(dev, n);
    }
    return n.el;
  }

  /** What a channel runs on now, in words, with the reading it follows; a line more when the running profile sets it. */
  #follows(c) {
    const cfg = runningConfig(c);
    const sensors = followedSensors(c);
    const now = followedNow(c);
    const unit = fanSensor(sensors[0])?.unit || '°C';
    let what;
    switch (cfg.mode) {
      case 'curve': {
        const all = curvesOf(c);
        const one = (/** @type {(typeof all)[0]} */ x, /** @type {string} */ cls) => (!x.id ? html`<span class=${cls}>${x.name}</span>`
          : fanCurve(x.id) ? html`<a class="${cls} cool-curve-link" href=${`#/cooling/curves/${enc(x.id)}`}>${x.name}</a>`
            : html`<span class="${cls} cool-bad">${tr('curveDeleted')}</span>`);
        // Of several, the one that sets the speed now stands out; the reading is its own.
        what = all.length < 2 ? one(all[0], 'cool-what')
          : html`<span class="cool-what cool-several" title=${all.map((x) => x.name).join(' + ')}>${all.map((x, i) => html`${i ? ' + ' : ''}${one(x, x.lead ? 'cool-lead' : 'cool-rest')}`)}</span>`;
        break;
      }
      case 'preset': what = html`<span class="cool-what">${tr('row.preset', { name: presetTitle(c.kind, cfg.preset) })}</span>`; break;
      case 'fixed': what = html`<span class="cool-what">${tr('fixedAt', { duty: Math.round(num(cfg.duty, 50)) })}</span>`; break;
      // Left alone and handed back: the mode says it all.
      default: what = html`<span class="cool-what cool-quiet" title=${cfg.mode === 'hardware' ? (c.gpu ? tr('row.card') : tr('row.hardware')) : tr('row.leftAlone')}>${tileText('noValue')}</span>`;
    }
    const reading = sensors.length ? html`<span class="cool-src"><span class="cool-src-name">${curveSensorsText({ sensors, combine: followedCombine(c) })}</span>
      <b>${typeof now === 'number' ? fmtValue(now, unit) : tileText('noValue')}</b><span class="cool-unit">${unit}</span></span>` : nothing;
    const by = isObj(c.profile?.config) ? html`<span class="cool-by">${tr('row.byProfile', { profile: c.profile?.name || store.profile?.active || '' })}</span>` : nothing;
    return html`<span class="cool-runs">${what}${reading}</span>${by}`;
  }

  /** One channel: its row, and under it, while it is open, its graph and settings. */
  #item(c, open, here) {
    const lv = liveOf(c);
    const st = FAN_STATE[lv.state];
    const key = chanKey(c);
    const gpu = c.gpu || null;
    const locked = !!gpu?.blocked;
    const mode = c.config?.mode || 'unmanaged';
    const driven = !['unmanaged', 'hardware'].includes(runningConfig(c).mode || 'unmanaged');
    const own = c.label || c.config?.label;
    const desc = [own && own !== c.name ? sensorName(c.name || '') : null, c.kind !== 'pump' && !gpu && num(c.fans) >= 1 ? tr('fact.fans', { n: num(c.fans) }) : null].filter(Boolean).join(' · ');
    const recent = this.#recentOf(c);
    const top = recent.stats();
    // From 0 to a round speed over the fastest of these minutes: a steady fan draws a steady line.
    const scale = Math.max(500, Math.ceil(((top.n ? top.max : 0) * 1.15) / 500) * 500);
    const options = modeOptions(c);
    const panel = `cool-open-${key.replace(/[^a-z0-9]/gi, '-')}`;
    const modeCell = locked
      ? html`<span class="cool-mode-text">${options.find((o) => o.value === mode)?.label || humanize(mode)}</span>`
      : html`<cd-select small hide-label data-role="mode" label=${tr('channelMode', { name: chanName(c) })} .options=${options} .value=${live(mode)} ?disabled=${!here}
          @change=${(/** @type {Event} */ e) => this.#setMode(c, e.currentTarget)}></cd-select>`;
    const t = open ? this.#trendOf(c) : null;
    return html`<div class="cool-item" role="listitem" ?data-open=${open} ${actions(this.#actions(c, open, here))}>
      <cd-channel-row data-key=${key} heading=${chanName(c)} description=${desc} kind=${c.kind === 'pump' ? 'pump' : 'fan'}
        .rpm=${lv.rpm} .duty=${driven || gpu ? lv.duty : null} ?no-rpm=${c.has_rpm === false} ?locked=${locked}
        tone=${st ? st[0] : ''} status=${st ? (lv.state === 'error' && c.error ? deviceError(c.error) : st[1]) : ''}
        .history=${recent} .span=${RECENT} .scale=${scale} .mode=${modeCell} .follows=${this.#follows(c)}
        ?open=${open} controls=${panel} @toggle=${() => this.#toggle(c)}></cd-channel-row>
      ${open && t ? html`<div class="cool-panel" id=${panel}>
          <cd-graph class="cool-trend" label=${t.follows ? tr('trendGraph', { name: chanName(c), sensors: t.label }) : tr('speedGraph', { name: chanName(c) })}
            .series=${t.series} span="600000" rows="2" min="0"></cd-graph>
          <fieldset class="cool-settings" ?disabled=${!here}><div class="cool-slot"></div></fieldset>
        </div>` : nothing}
    </div>`;
  }

  render() {
    const here = onThisPc();
    const otherPc = here ? nothing : html`<cd-note text=${tr('otherPc')}></cd-note>`;
    if (!store.fans) return html`${otherPc}<p class="cool-loading" role="status">${tr('loading')}</p>`;
    const list = this.channels;
    const absent = this.absent.map((/** @type {any} */ m) => this.#absentGroup(m, here));
    if (!list.length && absent.length) return html`${otherPc}<div class="cool-board kit-ch-board">${absent}</div>`;
    if (!list.length) {
      return html`${otherPc}<cd-empty heading=${this.device ? tr('noDeviceChannels') : tr('noChannels')}
        text=${this.device ? tr('noDeviceChannelsText') : tr('noChannelsText')}></cd-empty>`;
    }
    this.#seed(list);
    const byDev = new Map();
    for (const c of list) { if (!byDev.has(c.device)) byDev.set(c.device, []); byDev.get(c.device).push(c); }
    const groups = [...byDev];
    const names = deviceNames(groups);
    const key = this.openKey;
    const missing = this.linked && key && !list.some((c) => chanKey(c) === key);
    const modeHelp = [tr('modesIntro'), ...FAN_MODES.map(([v, label]) => tr('modeTipLine', { mode: label, help: FAN_MODE_HELP[v] }))];
    return html`${otherPc}
      ${missing ? html`<cd-note tone="warn" heading=${tr('missing')} text=${tr('missingText')}></cd-note>` : nothing}
      <div class="cool-board kit-ch-board">
        <div class="kit-ch-cols">
          <span aria-hidden="true">${tr('col.channel')}</span><span aria-hidden="true">${tr('col.speed')}</span><span aria-hidden="true">${tr('col.duty')}</span>
          <span aria-hidden="true">${tr('col.recent')}</span>
          <span><span aria-hidden="true">${tr('col.mode')}</span><cd-help label=${tr('aboutModes')} .text=${modeHelp}></cd-help></span>
          <span aria-hidden="true">${tr('col.follows')}</span>
        </div>
        ${repeat(groups, ([dev]) => dev, ([dev, chans], i) => html`<section class="cool-group" data-device=${dev}>
          ${this.#groupHead(dev, chans, names[i])}
          <div class="cool-rows" role="list" aria-label=${names[i]}>${repeat(chans, (c) => chanKey(c), (c) => this.#item(c, chanKey(c) === key, here))}</div>
        </section>`)}
        ${absent}
      </div>`;
  }

  updated() {
    const key = this.openKey;
    const open = this.channels.find((c) => chanKey(c) === key) || null;
    this.#mount(open, this.querySelector('.cool-slot'));
    if (!open) this.#trend = null;
    if (key !== this.#shownKey && store.fans) {
      this.#shownKey = key;
      this.#place(open ? key : '');
    }
  }
}
customElements.define('cd-cooling-fans', CdCoolingFans);

/**
 * <cd-cooling-curves>: the shared curves beside the one open (`selected`: its
 * id, or "new"), each with the fans and pumps that follow it.
 */
class CdCoolingCurves extends CdElement {
  static properties = {
    selected: {},
  };

  /** The open curve's editor (h(), sharedCurveEditor()). @type {any} */
  #ed = null;
  #edKey = '';
  #edShape = '';
  /** "Import from other programs" (fan-import.js), made once. @type {HTMLButtonElement | null} */
  #importBtn = null;

  constructor() {
    super();
    this.selected = '';
  }

  connectedCallback() {
    super.connectedCallback();
    const again = () => this.requestUpdate();
    for (const ev of ['fans', 'devices', 'status']) on(ev, again, this.life);
    on('fans-live', () => this.#ed?.live(), this.life);
    this.life.addEventListener('abort', () => this.#drop(), { once: true });
  }

  busy() {
    return !!this.#ed?.busy();
  }

  #drop() {
    this.#ed?.destroy();
    this.#ed = null;
    this.#edKey = '';
  }

  /** A curve's actions, for its row's context menu: open it; delete it (asked first). */
  #curveActions(cv, here) {
    return {
      name: cv.name,
      items: () => [
        { label: tr('menu.open'), icon: 'pulse', href: `#/cooling/curves/${enc(cv.id)}` },
        { separator: /** @type {true} */ (true) },
        { label: tr('menu.delete'), icon: 'trash', danger: true, disabled: !here, run: async () => {
          if (await deleteCurve(cv) && this.selected === cv.id) location.hash = '#/cooling/curves';
        } },
      ],
    };
  }

  /** Who follows a curve, by the names their rows show (with the device where two have the same name). */
  #followers(cv) {
    const channels = (store.fans?.channels || []).map((c) => ({ device: c.device, channel: c.channel, name: chanName(c) }));
    return followerNames(Array.isArray(cv.channels) ? cv.channels : [], channels, (d) => findDevice(d)?.name || d);
  }

  /** "Used by Port 1, Port 2 and Fans (Galahad II LCD)": who follows a curve, in its row of the list. */
  #users(cv) {
    const names = this.#followers(cv).map((f) => f.name);
    if (!names.length) return tr('notUsed');
    return names.length > 4 ? tr('usedByMore', { names: names.slice(0, 3).join(', '), n: names.length - 3 }) : tr('usedBy', { names: formatList(names) });
  }

  /** Who follows the open curve, each a link to its row on the board. */
  #usersLinked(cv) {
    const list = this.#followers(cv);
    if (!list.length) return tr('notUsed');
    return html`${tr('usedByLabel')} ${list.map((f, i) => html`${i ? ', ' : ''}${f.here
      ? html`<a href=${coolingHref(f)}>${f.name}</a>` : html`<span>${f.name}</span>`}`)}`;
  }

  render() {
    const curves = fanCurves();
    const sel = this.selected;
    const open = sel === 'new' ? null : curves.find((x) => x.id === sel) || null;
    const here = onThisPc();
    const newBtn = html`<cd-button icon="plus" label=${tr('newCurve')} href="#/cooling/curves/new" data-role="new-curve" ?disabled=${!here}></cd-button>`;
    this.#importBtn ||= importButton();
    this.#importBtn.disabled = !here;
    // None yet: the page's width for the empty state, with the ways to make one.
    if (!curves.length && !sel) {
      return html`<cd-empty class="cool-curves-empty" heading=${tr('noCurves')} .actions=${html`${newBtn}${this.#importBtn}<cd-help label=${tr('aboutCurves')} .text=${tr('curvesText')}></cd-help>`}></cd-empty>`;
    }
    const listEl = html`<div class="cool-list">
      <div class="cool-curves-top">${newBtn}${this.#importBtn}<cd-help label=${tr('aboutCurves')} .text=${tr('curvesText')}></cd-help></div>
      ${curves.length ? html`<cd-list label=${tr('tab.curves')}>${repeat(curves, (c) => c.id, (c) => html`<cd-item data-role=${`curve-${c.id}`} ${actions(this.#curveActions(c, here))}
          heading=${c.name} description=${curveSensorsText(c)} status=${this.#users(c)} href=${`#/cooling/curves/${enc(c.id)}`}
          ?selected=${c.id === sel} .graphic=${curveGlyphLit(c.points)}></cd-item>`)}</cd-list>`
        : html`<p class="cool-curves-text">${tr('noCurves')}</p>`}
    </div>`;
    const detail = sel === 'new' || open
      ? html`<section class="cool-detail cool-curve" aria-labelledby="cool-curve-h">
          <header class="cool-head"><div class="cool-head-text"><h2 id="cool-curve-h">${open ? open.name : tr('newCurve')}</h2>
            ${open ? html`<p class="cool-head-sub" data-role="curve-users">${this.#usersLinked(open)}</p>` : nothing}</div></header>
          <fieldset class="cool-settings" ?disabled=${!here}><div class="cool-slot"></div></fieldset>
        </section>`
      : sel
        ? html`<section class="cool-detail"><cd-empty heading=${tr('curveMissing')} text=${tr('curveMissingText')}
            .actions=${html`<cd-button label=${tr('allCurves')} href="#/cooling/curves"></cd-button>`}></cd-empty></section>`
        : html`<section class="cool-detail" hidden></section>`;
    return html`<cd-split class="cool-split" list="280px" detail="520px" showing=${sel ? 'detail' : 'list'} back-label=${tr('allCurves')}
      @back=${(/** @type {Event} */ e) => { e.preventDefault(); location.hash = '#/cooling/curves'; }}>${listEl}${detail}</cd-split>`;
  }

  updated() {
    const sel = this.selected;
    const open = sel === 'new' ? null : fanCurves().find((x) => x.id === sel) || null;
    const slot = this.querySelector('.cool-slot');
    if (!slot || (!open && sel !== 'new')) { this.#drop(); return; }
    const shape = JSON.stringify(open);
    if (this.#ed && this.#edKey === sel && shape !== this.#edShape) {
      if (this.#ed.busy() || this.#ed.el.contains(document.activeElement)) this.#edShape = shape;
      else this.#drop();
    }
    if (this.#ed && this.#edKey !== sel) this.#drop();
    if (!this.#ed) {
      const done = (/** @type {any} */ res) => { location.hash = res?.id ? `#/cooling/curves/${enc(res.id)}` : '#/cooling/curves'; };
      this.#ed = sharedCurveEditor(open, {
        onDone: (res) => { this.#drop(); done(res); this.requestUpdate(); },
        // Cancel drops the new curve without asking: that is what it is for.
        onCancel: sel === 'new' ? () => { this.#drop(); location.hash = '#/cooling/curves'; } : undefined,
      });
      this.#edKey = sel;
      this.#edShape = shape;
    } else this.#ed.live();
    if (this.#ed.el.parentNode !== slot) slot.replaceChildren(this.#ed.el);
  }
}
customElements.define('cd-cooling-curves', CdCoolingCurves);

/**
 * <cd-cooling-safety>: the critical-temperature override (`/api/fans/safety`)
 * as a settings form, in the dialog the page's strip opens: its switch and
 * limits, each saved at once. While it acts, the banner above every page says
 * so (notices.js).
 */
class CdCoolingSafety extends CdElement {
  static properties = {
    rows: { state: true },
  };

  constructor() {
    super();
    /** Each row's state: saving, saved or failed, with why. @type {Record<string, { state: string, message?: string }>} */
    this.rows = {};
  }

  connectedCallback() {
    super.connectedCallback();
    const again = () => this.requestUpdate();
    for (const ev of ['fans', 'status']) on(ev, again, this.life);
  }

  /** @param {string} id @param {Record<string, unknown>} change @param {any} control  the switch or the number field it was changed with */
  async #put(id, change, control) {
    this.rows = { ...this.rows, [id]: { state: 'saving' } };
    try {
      const r = await api.put('/api/fans/safety', change);
      if (store.fans && isObj(r)) store.fans.safety = r;
      this.rows = { ...this.rows, [id]: { state: 'saved' } };
      setTimeout(() => { if (this.rows[id]?.state === 'saved') this.rows = { ...this.rows, [id]: { state: '' } }; }, 2000);
    } catch (e) {
      this.rows = { ...this.rows, [id]: { state: 'failed', message: /** @type {any} */ (e)?.message || tr('safety.failed') } };
      reportError(e, tr('safety.failed'));
      // Not saved: the control shows the saved value again (the same value rendered again changes nothing in it).
      const saved = isObj(store.fans?.safety) ? store.fans.safety[id] : undefined;
      if (id === 'enabled') control.checked = saved !== false;
      else if (typeof saved === 'number') control.value = saved;
    }
    this.requestUpdate();
  }

  /** @param {string} id @param {string} heading @param {unknown} description @param {unknown} content @param {string} [help] */
  #row(id, heading, description, content, help = '') {
    const st = this.rows[id] || { state: '' };
    return html`<cd-setting-row id=${`setting-safety-${id}`} heading=${heading} .description=${description} help=${help}
      .content=${content} state=${st.state} message=${st.message || ''} locked=${onThisPc() ? nothing : tr('otherPc')}></cd-setting-row>`;
  }

  /** A number in °C. @param {string} key @param {string} label @param {number} value @param {number} min @param {number} max @param {boolean} off */
  #number(key, label, value, min, max, off) {
    return html`<cd-number data-role=${`safety-${key}`} label=${label} hide-label unit="°C" .value=${value} min=${min} max=${max} step="1"
      ?disabled=${off} @change=${(/** @type {Event} */ e) => this.#put(key, { [key]: /** @type {any} */ (e.currentTarget).value }, e.currentTarget)}></cd-number>`;
  }

  render() {
    const s = isObj(store.fans?.safety) ? store.fans.safety : null;
    if (!store.fans) return html`<p class="cool-loading" role="status">${tr('loading')}</p>`;
    if (!s) return html`<cd-note text=${tr('safety.older')}></cd-note>`;
    const off = !onThisPc();
    const on1 = s.enabled !== false;
    return html`<section class="cool-safety" id="fan-safety" aria-labelledby="fan-safety-h">
        <div class="kit-section-title"><h3 id="fan-safety-h">${tr('safety.card')}</h3><cd-help label=${tr('safety.about')} .text=${tr('safety.cardHint')}></cd-help></div>
        ${this.#row('enabled', tr('safety.on'), '', html`<cd-switch data-role="safety-enabled" label=${tr('safety.on')} hide-label .checked=${on1} ?disabled=${off}
          @change=${(/** @type {Event} */ e) => this.#put('enabled', { enabled: /** @type {any} */ (e.currentTarget).checked }, e.currentTarget)}></cd-switch>`)}
        ${SAFETY_LIMITS.map(([k, label]) => this.#row(k, tr('safety.limit', { part: label }), '',
          this.#number(k, tr('safety.limitNumber', { part: label }), num(s[k]), 30, 120, off || !on1)))}
        ${this.#row('hysteresis', tr('safety.below'), '', this.#number('hysteresis', tr('safety.belowNumber'), num(s.hysteresis), 1, 30, off || !on1), tr('safety.belowText'))}
      </section>
      ${typeof s.game_cpu_temp === 'number' ? html`<section class="cool-safety" aria-labelledby="fan-safety-game-h">
        <h3 id="fan-safety-game-h">${tr('safety.gameCard')}</h3>
        ${this.#row('game_cpu_temp', tr('safety.game'), '', this.#number('game_cpu_temp', tr('safety.gameNumber'), num(s.game_cpu_temp), 50, 100, off), `${tr('safety.gameText')} ${tr('safety.gameHelp')}`)}
      </section>` : nothing}`;
  }
}
customElements.define('cd-cooling-safety', CdCoolingSafety);

/** A window this wide or wider shows the list of curves beside the one open (a page of 768 px), and opens the first one. */
const WIDE = '(min-width: 900px)';

/**
 * The Cooling page: its header with the tabs, the strip with the cooling
 * profile, the temperatures and the fan safety (which opens in a dialog,
 * also at `#/cooling/safety`), and the tab the address names.
 */
class CdCoolingPage extends CdElement {
  static properties = {
    route: { attribute: false },
    view: { state: true },
    failed: { state: true },
    safety: { state: true },
  };

  /** @type {HTMLElement | null} */
  #pawnio = null;

  constructor() {
    super();
    /** @type {string[]} */
    this.route = [];
    /** @type {ReturnType<typeof viewOf> | null} */
    this.view = null;
    this.failed = '';
    /** The fan safety's dialog is open. */
    this.safety = false;
    this.mq = matchMedia(WIDE);
  }

  connectedCallback() {
    super.connectedCallback();
    const again = () => this.requestUpdate();
    for (const ev of ['fans', 'devices', 'status', 'features', 'profile']) on(ev, again, this.life);
    this.mq.addEventListener('change', again, { signal: this.life });
    // An AIO's curves follow the CPU temperature: PawnIO, when it is missing.
    this.#pawnio = pawnioNotice(this.life, { only: 'aio' });
    loadDevices().catch(() => {});
    // Read anew on every tick (the temperatures, what each channel follows, the
    // curve's live point and the graphs come from this answer); poll() waits
    // while the window is hidden.
    let first = true;
    poll(async () => {
      try {
        await loadFans(true);
        this.failed = '';
      } catch (e) {
        if (first) this.failed = /** @type {any} */ (e)?.message || String(e);
      }
      first = false;
    }, 2000, this.life);
  }

  /** @param {import('../base/lit.js').PropertyValues<this>} changed */
  willUpdate(changed) {
    if (changed.has('route')) {
      const next = viewOf(this.route);
      // Unsaved work was asked about on the way here (shell.js, guardUnsaved).
      if (!this.view || hrefOf(next) !== hrefOf(this.view)) this.view = next;
      if (next.safety) this.safety = true;
    }
    const v = this.view;
    if (!v) return;
    const list = store.fans?.channels || [];
    // A device's address opens its first channel.
    if (v.tab === 'fans' && !v.key && v.device && store.fans) {
      const first = list.find((c) => c.device === v.device);
      if (first) { this.view = { ...v, key: chanKey(first), device: '' }; history.replaceState(history.state, '', coolingHref(first)); }
    }
    if (v.tab === 'curves' && !v.curve && store.fans && this.mq.matches && fanCurves()[0]) {
      const id = fanCurves()[0].id;
      this.view = { ...v, curve: id };
      history.replaceState(history.state, '', `#/cooling/curves/${enc(id)}`);
    }
  }

  /**
   * The strip over the tabs' content: the cooling profile (Quiet, Balanced,
   * Performance or Custom) with a line of what it means now, the temperatures
   * the fans answer to, and the fan safety's state, which opens it.
   */
  #strip() {
    const fans = store.fans;
    if (!fans) return nothing;
    const cooling = (fans.channels || []).filter((c) => !c.gpu);
    const { value, offered } = coolingProfile(cooling, fans.presets || []);
    const s = isObj(fans.safety) ? fans.safety : null;
    const on1 = !!s && s.enabled !== false;
    const key = keySensors(fans.sensors || []);
    const temps = /** @type {const} */ ([['cpu', 'CPU', 'cpu_critical'], ['gpu', tr('strip.gpu'), 'gpu_critical'], ['coolant', tr('safety.coolant'), 'coolant_critical']])
      .filter(([k]) => k === 'cpu' || key[k]);
    const options = [...offered.map((p) => ({ value: p.name.toLowerCase(), label: presetWords(p).name, title: presetWords(p).description || undefined })), { value: 'custom', label: tr('custom'), title: tr('customTitle') }];
    const chosen = offered.find((p) => p.name.toLowerCase() === value);
    const n = modeCounts(cooling.map((c) => runningConfig(c).mode));
    const parts = [
      n.curve ? tr('part.curve', { n: n.curve }) : '', n.preset ? tr('part.preset', { n: n.preset }) : '',
      n.fixed ? tr('part.fixed', { n: n.fixed }) : '', n.hardware ? tr('part.hardware', { n: n.hardware }) : '',
      n.unmanaged ? tr('part.alone', { n: n.unmanaged }) : '',
    ].filter(Boolean);
    // A profile picked says nothing more (its description is the option's tooltip); Custom says what runs.
    const meaning = chosen ? '' : n.unmanaged === cooling.length ? tr('strip.allAlone') : formatList(parts);
    const safetyWord = !s ? '' : s.active ? tr('strip.safetyActive') : on1 ? tr('strip.safetyOn') : tr('strip.safetyOff');
    return html`<section class="cool-strip" aria-label=${tr('strip.label')}>
      ${cooling.length && offered.length ? html`<fieldset class="cool-profile" data-role="cooling-profile" ?disabled=${!onThisPc()}>
        <legend class="vh">${tr('profile')}</legend>
        <span class="cool-profile-label"><span aria-hidden="true">${tr('profile')}</span><cd-help label=${tr('aboutProfile')} .text=${tr('profileHelp')}></cd-help></span>
        <cd-segmented label=${tr('profile')} hide-label .options=${options} .value=${live(value)}
          @change=${(/** @type {Event} */ e) => this.#applyProfile(/** @type {any} */ (e.currentTarget), cooling, value)}></cd-segmented>
        ${meaning ? html`<p class="cool-profile-now" data-role="profile-now">${meaning}</p>` : nothing}
      </fieldset>` : nothing}
      <dl class="cool-temps" aria-label=${tr('strip.temps')}>${temps.map(([k, label, limit]) => {
        const t = key[k];
        const v = typeof t?.value === 'number' ? t.value : null;
        return html`<div data-key=${k} title=${on1 && s ? tr(k === 'coolant' ? 'strip.limitCoolant' : 'strip.limit', { limit: Math.round(num(s[limit])) }) : nothing}>
          <dt>${label}</dt><dd>${v === null ? html`<span class="cool-quiet" title=${tr('noReading')}>${tileText('noValue')}</span>` : html`<b>${fmtValue(v, '°C')}</b> °C`}</dd></div>`;
      })}</dl>
      ${s ? html`<button type="button" class="cool-safety-btn" data-role="safety" data-tone=${s.active ? 'bad' : on1 ? 'ok' : 'warn'}
          aria-haspopup="dialog" title=${on1 ? tr('strip.safetyLimits', { cpu: Math.round(num(s.cpu_critical)), gpu: Math.round(num(s.gpu_critical)), coolant: Math.round(num(s.coolant_critical)) }) : nothing}
          @click=${() => { this.safety = true; }}>${litIcon(s.active || !on1 ? 'warn' : 'check')}<span>${safetyWord}</span>${litIcon('chev', 'cool-safety-go')}</button>` : nothing}
      ${this.#unkept()}
      ${this.#runningProfile()}
    </section>`;
  }

  /** What a file brought and nobody kept on this PC yet: it runs carefully until then. */
  #unkept() {
    const what = [
      ...(store.fans?.channels || []).filter((c) => c.unkept).map(chanName),
      ...store.fans?.safety?.unkept ? [tr('unkept.safety')] : [],
    ];
    if (!what.length) return nothing;
    const keep = (/** @type {any} */ b) => b.run(async () => {
      try {
        await api.post('/api/fans/imported/keep');
        toast(tr('unkept.kept'), { kind: 'ok' });
      } catch (e) { toast(tr('unkept.failed', { why: /** @type {any} */ (e)?.message || String(e) }), { kind: 'error' }); }
      await loadFans(true).catch(() => {});
    });
    return html`<p class="cool-profile-running" data-role="fans-unkept">${litIcon('warn')}<span>${tr('unkept.what', { what: formatList(what) })}</span>
      <cd-help label=${tr('unkept.about')} .text=${tr('unkept.help')}></cd-help>
      <cd-button small label=${tr('unkept.keep')} busy-label=${tr('unkept.keeping')} data-role="fans-keep" ?disabled=${!onThisPc()}
        @click=${(/** @type {Event} */ e) => keep(e.currentTarget)}></cd-button></p>`;
  }

  /** The channels the running profile sets over their mode, and a way to take them out of it. */
  #runningProfile() {
    const set = (store.fans?.channels || []).filter((c) => isObj(c.profile));
    const name = set[0]?.profile?.name || store.profile?.active || '';
    if (!set.length || !name) return nothing;
    const back = async (/** @type {any} */ b) => {
      if (!(await confirmDialog({
        title: tr('removeAsk', { profile: name }),
        message: tr('removeText', { profile: name, n: set.length }),
        confirm: tr('remove'), danger: false,
      }))) return;
      b.busy = true;
      try {
        await api.put(`/api/profiles/${enc(name)}/settings`, { fans: {} });
        toast(tr('profileNoFans', { profile: name }), { kind: 'ok' });
      } catch (e) { reportError(e, tr('profileFailed', { profile: name })); }
      b.busy = false;
      await loadFans(true).catch(() => {});
    };
    return html`<p class="cool-profile-running">${tr('profileSetsList', { profile: name, channels: formatList(set.map(chanName)) })}
      <cd-button small label=${tr('removeFrom', { profile: name })} busy-label=${tr('removing')} data-role="profile-clear" ?disabled=${!onThisPc()}
        @click=${(/** @type {Event} */ e) => back(e.currentTarget)}></cd-button></p>`;
  }

  /**
   * Every fan and pump to the preset of the profile chosen. Custom brings back what each
   * ran before a profile (the service keeps that); with nothing to bring back it changes nothing.
   */
  async #applyProfile(seg, list, shown) {
    const name = seg.value;
    if (name === 'custom') {
      try {
        await api.post('/api/quick', { action: 'cooling', preset: 'custom' });
        toast(tr('customBack'), { kind: 'ok', timeout: 2000 });
      } catch (e) {
        if (/** @type {any} */ (e)?.status === 404) toast(tr('customNothing'));
        else reportError(e, tr('changeFailed', { name: tr('profile') }));
        seg.value = shown;
      }
      await loadFans(true).catch(() => {});
      this.requestUpdate();
      return;
    }
    // Cancel changes nothing: the choice goes back, and an open channel keeps its edits.
    if (!(await confirmNoTemperature(list)) || !(await confirmTakeOver(list, tr('useEverywhere', { name: presetTitle('fan', name) })))) { seg.value = shown; return; }
    const sensor = defaultSensor();
    let done = 0;
    for (const c of list) {
      const p = fanPresets(c.kind).find((x) => x.name.toLowerCase() === name || x.id === name);
      if (!p) continue;
      try {
        await putFan(c, { mode: 'preset', preset: p.id, ...c.config?.sensor ? {} : { sensor } });
        done++;
      } catch (e) { reportError(e, tr('changeFailed', { name: chanName(c) })); }
    }
    toast(tr('presetOn', { name: presetTitle('fan', name), n: done }), { kind: 'ok', timeout: 2000 });
    this.requestUpdate();
  }

  /** The safety's dialog closed: its address, if it was open by it, becomes the page's. */
  #safetyClosed() {
    this.safety = false;
    if (location.hash === '#/cooling/safety') location.replace('#/cooling');
  }

  render() {
    const v = this.view || viewOf(this.route);
    const labels = { fans: tr('tab.fans'), curves: tr('tab.curves') };
    const items = /** @type {const} */ (['fans', 'curves']).map((t) => ({ value: t, label: labels[t], href: t === 'fans' ? '#/cooling' : `#/cooling/${t}` }));
    const older = store.features.fans === false;
    const failed = !!this.failed && !store.fans;
    const body = older ? html`<cd-note text=${tr('older')}></cd-note>`
      : failed ? html`<cd-note tone="bad" text=${tr('loadFailed', { why: this.failed })}></cd-note>`
        : v.tab === 'curves' ? html`<cd-cooling-curves selected=${v.curve}></cd-cooling-curves>`
          : html`<cd-cooling-fans linked selected=${v.key}></cd-cooling-fans>`;
    const list = store.fans?.channels || [];
    const test = v.tab === 'fans' && !older && list.some((/** @type {any} */ c) => c.has_rpm !== false)
      ? html`<cd-button data-role="test-fans" label=${tr('testFans')} ?disabled=${!onThisPc()} @click=${() => testFans(store.fans?.channels || [])}></cd-button>` : null;
    return html`<cd-page heading=${tr('title')} .actions=${test}
      .nav=${html`<cd-tabs label=${tr('title')} .items=${items} value=${v.tab}></cd-tabs>`}>
      ${this.#pawnio}
      ${older || failed ? nothing : this.#strip()}
      ${body}
      <cd-dialog heading=${tr('safety.title')} size="m" ?open=${this.safety && !older}
        .body=${() => (this.safety ? html`<cd-cooling-safety></cd-cooling-safety>` : nothing)}
        @close=${() => this.#safetyClosed()}></cd-dialog>
    </cd-page>`;
  }
}
customElements.define('cd-cooling-page', CdCoolingPage);

PAGES.cooling = litPage('cd-cooling-page', { title: tr('title'), key: () => 'cooling' });

/**
 * A device's Fans tab: the same list and channel as Cooling's, for this device
 * alone, without a page header. It reads the fans every 2 s while it is open.
 * @param {{ deviceId: string, el: HTMLElement, signal: AbortSignal }} opts
 */
export function fanControlView({ deviceId, el, signal }) {
  const view = /** @type {CdCoolingFans} */ (document.createElement('cd-cooling-fans'));
  view.device = deviceId;
  el.append(view);
  signal.addEventListener('abort', () => view.remove(), { once: true });
  // Nothing to refresh from outside (the device page calls a tab's refresh() on
  // each of its own updates, and it updates on every answer read here): the
  // poll below is the only reader.
  poll(() => loadFans(true).catch(() => {}), 2000, signal);
}
