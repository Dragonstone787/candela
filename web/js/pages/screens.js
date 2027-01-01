// Screens: small displays on hardware (a motherboard's LCD panel, AIO pump
// heads) and dashboard windows on a monitor. Not the "screens" of screen
// ambience, which are monitors. They have no page of their own: each is on the
// Screen tab of the device it is built into in Devices, or an entry of its own
// there (pages/devices/tabs.js, screenTab). This module is that tab's card
// (lcdCard) and what Devices' "Add a device" shows of the screens Candela drives
// (supportedScreensDialog).

import { clamp, clone, debounce, enc, isObj, num, uid } from '../lib/util.js';
import { fmtFixed, fmtNum, fmtValue, humanize, jsonErrorText } from '../lib/format.js';
import { layoutName, ownLayout } from '../lib/reading-names.js';
import { signalOptions, signalTitle } from '../lib/signals.js';
import { deviceError, handBackOf, handBackText, screenNeeds, screenTries } from '../lib/devices.js';
import { bytesToBase64, cutBytes, fillTemplate, typeFirst, unitDecimals } from '../lib/lcd.js';
import { fetchEvery } from '../lib/screen-window.js';
import {
  api, apiMaybe, append, btn, busy, fill, guardUnsaved, h, icon, iconBtn, loadDevices, loadSupported, LONG_TIMEOUT, reportError, store, toast,
} from '../core.js';
import { openDialog } from '../kit/dialog.js';
import {
  badge, combobox, confirmDialog, copyBtn, fader, formRow, infoTip, kitRow, note, numberInput, poll, segmented, selectInput, switchInput,
} from '../ui.js';
import { onThisPc } from '../shell.js';
import { deviceLedCount, loadLcds, STATE_BADGE } from '../data.js';
import { LivePicture } from '../live-picture.js';
import { optionRows } from '../editors/options.js';
import { signalField } from '../editors/signal-browser.js';
import { choosePicture, lcdPictureSection } from '../editors/lcd-pictures.js';
import {
  contactsText, GLACIAL_ISSUE, isGlacialPanel, problemTitle, progressOf, TOOL_RELEASES, versionText,
} from '../lib/firmware-downloads.js';
import { needsText, triesText } from './devices/model.js';
import { windowSection } from '../editors/lcd-windows.js';
import { keptLayouts, lcdDesigner } from '../editors/lcd-designer.js';
import { loadPrograms, pickPrograms, programChips } from '../editors/program-picker.js';
import '../kit/progress.js';
import { copyName, setActions } from '../kit/menu.js';
import { formatNumber, messages } from '../lib/i18n.js';
import { optionText } from '../lib/device-words.js';

const t = messages('screens', {
  digitDisplay: 'digit display',
  'mode.dashboard': 'Dashboard',
  'mode.dashboard.help': 'Candela draws a dashboard with live values and sends it whenever the picture changes.',
  'mode.hardware_monitor': 'Hardware monitor',
  'mode.hardware_monitor.help': 'The panel draws its own hardware monitor with the labels and values Candela sends, about once a second.',
  'mode.wallpaper': 'Wallpaper',
  'mode.wallpaper.help': 'One of the wallpapers built into the panel.',
  'mode.flash_image': 'Your wallpaper',
  'mode.flash_image.help': 'A picture stored in the panel’s flash memory. Upload one below.',
  'mode.animation': 'Animation',
  'mode.animation.help': 'One of the animations built into the panel.',
  'mode.device': 'Its own screen',
  'mode.device.help': 'The device’s own picture, such as an AIO’s coolant display.',
  'mode.idle': 'Leave as is',
  'mode.idle.help': 'Candela sends nothing, so the screen keeps showing what it shows now.',
  'mode.off': 'Off',
  'mode.off.help': 'The screen is dark.',
  'mode.deviceAio': 'AIO’s own screen',
  'reading.coolant': 'Coolant',
  'reading.pump': 'Pump',
  'reading.fans': 'Fans',
  'suits.round': 'Round screens',
  'suits.square': 'Square screens',
  'suits.tall': 'Tall panels',
  'suits.wide': 'Wide screens',
  modeNeeds: '{mode}: {needs}',
  unsaved: 'the layout you are editing',
  songPlaying: 'Song playing',
  'conn.serial': 'USB serial',
  'conn.bulk': 'USB bulk (WinUSB on Windows)',
  'conn.disk': 'USB disk',
  'conn.hid': 'USB HID',
  loading: 'Loading…',
  rescan: 'Rescan',
  rescanFound: { one: 'Rescan found 1 screen.', other: 'Rescan found {n} screens.' },
  rescanDone: 'Rescan done.',
  rescanning: 'Rescanning…',
  rescanTitle: 'Look for screens and every other device again',
  onlyHere: 'Only on the PC Candela runs on',
  supported: 'Supported screens',
  supportedText: 'Candela drives the small screens below. One built into a device, such as an AIO’s pump head or a motherboard’s panel, is on that device’s Screen tab; one of its own is an entry in Devices. Demo devices add two virtual screens, and a dashboard window shows a dashboard on a monitor.',
  close: 'Close',
  supportedCount: 'Supported screens ({n})',
  'th.screen': 'Screen',
  'th.maker': 'Maker',
  'th.connection': 'Connection',
  'th.status': 'Status',
  experimental: 'Experimental',
  experimentalTitle: 'Untested on real hardware; turn on experimental drivers (Modules) to use it',
  supportedWindows: 'On Windows, close Armoury Crate and L-Connect first. The USB-bulk models and the ASUS panel’s flash upload need the WinUSB driver on that interface.',
  noScreens: 'This Candela service lists no screens.',
  supportedFailed: 'Couldn\'t load the supported screens: {why}',
  hidOff: 'Native USB drivers are off, so Candela only shows virtual screens. {link}.',
  hidOffLink: 'Turn them on in Settings › This PC',
  experimentalOff: 'Screens marked Experimental only open while experimental drivers are on. {link}, then rescan.',
  experimentalOffLink: 'Change it in Modules',
  'cap.liveRaw': 'Its screen: live dashboards, up to {fps} fps, sent as pixels, only where the picture changed.',
  'cap.live': 'Its screen: live dashboards, up to {fps} fps, sent as {format}.',
  'cap.noLive': 'Its screen: no live pictures; the panel shows its own screens, fed with Candela’s values.',
  'cap.hwMonitor': {
    one: 'Its screen’s built-in hardware monitor: 1 layout, labels up to {label} bytes, values up to {value}.',
    other: 'Its screen’s built-in hardware monitor: {n} layouts, labels up to {label} bytes, values up to {value}.',
  },
  'cap.wallpapers': { one: 'Its screen has 1 built-in wallpaper.', other: 'Its screen has {n} built-in wallpapers.' },
  'cap.animations': { one: 'Its screen has 1 built-in animation.', other: 'Its screen has {n} built-in animations.' },
  'cap.both': 'Its screen has {wallpapers} and {animations}.',
  'cap.wallpaperCount': { one: '1 built-in wallpaper', other: '{n} built-in wallpapers' },
  'cap.animationCount': { one: '1 built-in animation', other: '{n} built-in animations' },
  'cap.keepalive': 'Sends its screen a keepalive every {ms} ms, as it needs.',
  'row.source': 'Source',
  'row.id': 'Screen id',
  'row.location': 'Screen location',
  'row.serial': 'Screen serial',
  'row.firmware': 'Screen firmware',
  'row.screenSource': 'Screen source',
  ownerScreen: '{name} screen',
  changeFailed: 'Couldn\'t change {name}',
  use: 'Use {name}',
  turnOnFailed: 'Couldn\'t turn on {name}',
  turnOffFailed: 'Couldn\'t turn off {name}',
  turnedOn: '{name} turned on',
  turnedOff: '{name} turned off; it is left to the device',
  screen: 'Screen',
  pixels: '{w} × {h} pixels',
  digitDisplayMeta: 'Digit display',
  roundSuffix: ', round',
  driverSuffix: ', driver {driver}',
  // The screen card's context menu.
  menuTurnOn: 'Turn on',
  menuTurnOff: 'Turn off',
  reconnect: 'Reconnect',
  reconnecting: 'Reconnecting…',
  reconnectTitle: 'Close this screen and open it afresh, as a restart of Candela would',
  reconnectFailed: 'Reconnecting failed',
  heldOff: '{name} is turned off, and this screen is part of it, so the screen is off too. Turn {name} on to use the screen again.',
  stopsReadings: 'While it shows pictures, the cooler gives no coolant or speed readings, maybe until the next power cut.',
  shows: 'What {name} shows',
  offWith: 'Off with {name}',
  offWithText: 'The screen is part of it, so it is left to the device too.',
  offInCandela: 'Turned off in Candela',
  leftToDevice: 'The screen is left to the device.',
  starting: 'Starting…',
  waking: 'Waking the screen up.',
  handingBack: 'Handing the screen back…',
  handedBack: 'Handed back',
  handedBackText: 'The screen shows its own picture, or its maker’s app’s, until you take it back.',
  gaveUp: 'Stopped after repeated failures',
  gaveUpText: 'Rescan to try again.',
  tryOf: 'Try {n} of {limit}',
  tryAgain: 'Try again',
  triesNoPicture: 'No picture',
  otherPrograms: 'Other lighting programs',
  notRunning: 'Not running',
  notRunningText: 'Rescan after fixing the problem above.',
  stopped: 'Stopped',
  slotsSent: 'Values sent to the panel',
  slotsNote: 'The panel draws these in its own style.',
  wallpaperN: 'Built-in wallpaper {n}',
  animationN: 'Built-in animation {n}',
  byPanel: 'Shown by the panel itself.',
  flashSlotN: 'Your wallpaper, slot {n}',
  fromFlash: 'Shown from the panel’s flash memory.',
  slotUnsure: 'In place of slot {n}: its last write stopped half-way.',
  slotUnsureNote: 'Slot {n}: the last write stopped half-way, so Candela doesn’t show it. Store a picture in it again or erase it.',
  noPictures: 'Candela sends no pictures.',
  leftAsIs: 'Left as it is',
  sendsNothing: 'Candela sends nothing to this screen.',
  screenOff: 'Screen off',
  waiting: 'Waiting for the first picture…',
  stopping: 'Stopping',
  turnedOffBadge: 'Turned off',
  writingFlash: 'Writing flash',
  frames: { one: '{count} frame', other: '{count} frames' },
  signal: 'Signal {name}',
  livePicture: 'Live picture, as sent to the screen',
  livePictureFps: 'Live picture, as sent to the screen, up to {fps} fps',
  virtualPicture: 'A virtual screen: the picture is an impression of the real panel.',
  noLivePicture: 'No live picture: the panel draws its own hardware monitor.',
  modeLabel: 'What the screen shows',
  isDefault: 'This is the screen’s default.',
  showsRow: 'Shows',
  lianliNote: 'Once Candela has drawn on this AIO’s screen, its own coolant display only comes back after its power is cut, so Candela leaves it alone until you choose a dashboard.',
  wallpaper: 'Wallpaper',
  animation: 'Animation',
  slot: 'Slot',
  slotN: 'Slot {n}',
  slotHelp: 'Upload a picture into a slot under Flash memory.',
  brightnessUnset: 'Not set yet: the screen keeps its own brightness until you change it.',
  brightnessOf: '{name} brightness',
  brightness: 'Brightness',
  brightnessPanel: 'The panel takes a new brightness at most once a second; it also stores its standby setting with it.',
  layouts: 'Layouts',
  otherLayouts: 'Layouts made for other screens',
  customLayout: 'Custom layout',
  yourLayout: 'Your layout',
  useLayout: 'Use “{name}”?',
  useLayoutText: 'Your own layout is replaced and not kept anywhere else. Copy its JSON first if you want to keep it.',
  replaceLayout: 'Replace my layout',
  otherLayoutsHelp: 'They work here too, but parts may be cut off or stretched.',
  layoutError: 'The saved layout could not be used, so the default is shown.',
  layout: 'Layout',
  fpsLabel: 'Dashboard frame rate',
  fps: 'Frame rate',
  fpsHelp: 'Pictures are only sent when they change. Higher rates make gauges move more smoothly and cost more CPU; {fps} fps suits most dashboards.',
  zoomLabel: 'Dashboard zoom',
  textSizeLabel: 'Dashboard text size',
  asDesigned: 'As designed',
  asDesignedTitle: 'Zoom and text size back to 100 %',
  zoom: 'Zoom',
  zoomHelp: 'Grows the whole dashboard around the middle of the screen: for unused space at the edges, or a frame that hides them.',
  textSize: 'Text size',
  textSizeHelp: 'Makes the numbers and labels bigger (or smaller) on top of the zoom. Very large text may run into other parts; the picture shows how it looks.',
  colours: 'Colours',
  coloursLabel: 'Dashboard colours',
  'colours.layout': 'Layout',
  'colours.lighting': 'Lighting',
  coloursHelp: 'With Lighting, the dashboard’s accent and second colour follow the lights as they are now, and its rings, bars and graphs follow with them. They are made light enough to read. Numbers, warnings and colours the layout fixes as #rrggbb keep their own. When the lights are off, the layout’s own colours come back.',
  coloursNow: 'The colours now',
  lightingFrom: 'From',
  lightingFromLabel: 'Whose lights',
  fromOwn: 'This device ({name})',
  fromAll: 'All devices',
  fromGone: '{id}: not on this PC',
  fromGoneHelp: 'That device isn’t on this PC, so the screen takes its own device’s lights meanwhile.',
  fromHelp: 'The lights as they are now, before brightness: with effects, game lighting and reactions.',
  lightsBehind: 'Background',
  lightsBehindLabel: 'The lights behind the dashboard',
  lightsBehindHelp: 'The lights, blurred and dimmed, behind the dashboard. A layout with a picture as its background keeps the picture.',
  burnIn: 'Burn-in care',
  burnInHelp: 'Against burn-in on OLED panels: the picture moves by a pixel every few minutes, and a layout that stays the same for 30 minutes is dimmed until the layout changes, the PC’s screen turns on or the PC is unlocked.',
  values: 'Values on the screen',
  draftNote: 'The layout editor below has changes that are not applied yet. Apply or revert them first.',
  valuesFailed: 'Couldn\'t change the values on {name}',
  'kind.ring': 'Gauge',
  'kind.bar': 'Bar',
  'kind.value': 'Number',
  'kind.sparkline': 'Graph',
  'kind.text': 'Text',
  kindLabeled: '{kind} “{label}”',
  pickValue: 'Pick a sensor or value',
  valueAria: 'What {what} (element {i}) shows',
  noValue: 'no value',
  label: 'Label',
  labelOf: 'Label of {what}',
  elementN: 'Element {i} in the layout',
  textN: 'Text {i}',
  noValues: 'This layout shows no values.',
  valuesHelpPreset: 'Pick any sensor for a value: search by its name or its hardware (“hot spot”, “5090”, “coolant”). Changing one saves your own copy of “{name}”.',
  valuesHelp: 'Pick any sensor for a value: search by its name or its hardware (“hot spot”, “5090”, “coolant”). Text uses {signal} placeholders; “+ value” puts one in. {media.title} and {media.artist} show the song playing.',
  editLayout: 'Advanced: the layout as JSON',
  turn: 'Layouts in turn',
  turnHelp: 'Shows the layout above and these one after the other. After you change the layout above, it stays for a minute.',
  turnEvery: 'Each for',
  turnSeconds: 'Seconds each layout shows',
  turnLayouts: 'Then',
  turnLayout: 'Layout {n} in turn',
  turnAdd: 'Add a layout',
  turnPicture: 'Add a picture…',
  turnRemove: 'Remove layout {n}',
  rules: 'Layouts in games',
  rulesHelp: 'Show another layout while a game or program runs. The first rule whose game runs wins; otherwise the layout above shows. To show only parts of a layout in a game, use groups in the designer.',
  whileRuns: 'While',
  showsLayout: 'Show',
  ruleLayout: 'Layout of rule {n}',
  copyOfMine: 'A copy of {name}',
  chooseGames: 'Choose games',
  changeGames: 'Change games',
  gamesForRule: 'Games for rule {n}',
  ruleIntro: 'The layout shows while one of these runs.',
  noGameYet: 'No game yet: choose some.',
  addRule: 'Add a layout for a game…',
  removeRule: 'Remove',
  unsavedChanges: 'unsaved changes',
  layoutJson: '{name} layout as JSON',
  bindingsLabel: 'Values shown by the layout',
  notObject: 'A layout is a JSON object, in braces { }.',
  elementsList: '"elements" must be a list.',
  validJson: { one: 'Valid JSON, 1 element', other: 'Valid JSON, {n} elements' },
  apply: 'Apply',
  revert: 'Revert',
  revertTitle: 'Go back to the layout the screen shows',
  format: 'Format',
  notAccepted: 'The service would not accept this layout.',
  mayNotLook: 'It may not look right on this screen:',
  missingValues: 'No value right now for {names}; shown as -- until there is one.',
  missingPictures: 'No kept picture {names}: nothing is drawn in its place. Choose one under Pictures.',
  unreadablePictures: '{names} can\'t be read for the screen: nothing is drawn in its place. Upload a shorter or smaller version.',
  checkFailed: 'Couldn\'t check the layout: {why}',
  signalPlaceholder: 'A signal, e.g. gpu.temp',
  signalOf: 'Signal of element {what}',
  textOf: 'Text of element {what}',
  bindingsHelp: 'Values on the layout: pick another signal for any of them. Text uses {signal} or {signal:1} placeholders; {media.title} and {media.artist} show the song playing.',
  applied: 'Layout applied',
  notApplied: 'Not applied; the screen keeps its layout.',
  applying: 'Applying…',
  copyJson: 'Copy JSON',
  copied: 'Layout copied',
  elementsHelp: 'Elements: ring, bar, value, text, sparkline, circle, rect and image (a picture by its id, or media.art for the song’s cover). Positions are fractions of the width and height; sizes are fractions of the shorter side. Press Ctrl+S to apply.',
  insertValue: '+ value',
  insertInto: 'Insert a signal into {what}',
  theText: 'the text',
  hwLayout: 'Hardware-monitor layout',
  theme: 'Theme',
  themeN: 'Theme {n}',
  monitorLayout: 'Monitor layout',
  oneTheme: 'This layout only exists in this theme.',
  valuePlaceholder: 'Value, e.g. {cpu.temp:1} °C',
  slotLabel: 'Slot {n} label',
  slotValue: 'Slot {n} value',
  tooLongLabels: 'Too long: the panel shows labels up to {max} bytes.',
  tooLongValues: 'Too long: the panel shows values up to {max} bytes.',
  useDefaults: 'Use the default values',
  panelValues: { one: 'Values on the panel (1 slot)', other: 'Values on the panel ({n} slots)' },
  slotsHelp: 'Each slot has a label and a value. Put signals in braces: {cpu.temp:1} °C shows the CPU temperature with one decimal; {media.title} and {media.artist} show the song playing; {{ and }} write braces. Labels hold up to {label} bytes and values up to {value}; the panel cuts longer text.',
  options: 'Screen options',
  flash: 'Flash memory',
  slots: { one: '1 slot', other: '{n} slots' },
  flashHelp: {
    one: 'The panel keeps up to 1 picture of {w}×{h} pixels in its flash memory, for “Your wallpaper”. Writing flash wears it a little each time, so Candela only writes it when you confirm.',
    other: 'The panel keeps up to {n} pictures of {w}×{h} pixels in its flash memory, for “Your wallpaper”. Writing flash wears it a little each time, so Candela only writes it when you confirm.',
  },
  uploadFlash: 'Upload wallpaper to flash…',
  mustRun: 'The screen must be running',
  eraseSlotMenu: 'Erase a slot…',
  panelFirmware: 'Panel firmware',
  glacialText: 'Live pictures need a firmware that exists only for the X870E Extreme’s panel, and the Glacial’s panel would have no way back to ASUS’s firmware. {link}.',
  glacialLink: 'Follow the community’s issue',
  experimentalNote: 'Experimental driver: not yet tested on real hardware. If the screen behaves oddly, turn it off here and cut its power once.',
  cropAria: 'The picture as the panel will show it. Drag to move it.',
  choosePictureAria: 'Choose a picture',
  picture: 'Picture',
  choosePicture: 'Choose a picture…',
  fileTypes: 'PNG, JPEG, WebP or GIF; it is cropped to the panel.',
  fit: 'Fit',
  fitCover: 'Fill the panel',
  fitContain: 'Whole picture',
  flashSlot: 'Flash slot',
  noPicture: 'No picture chosen',
  agreeFlash: 'I understand that this writes the panel’s flash memory, slot {n}.',
  notPicture: 'That file is not a picture the browser can read.',
  cancel: 'Cancel',
  writeFlash: 'Write to flash',
  written: 'Written to flash slot {n}; {name} shows it now',
  notWritten: 'Not written.',
  writing: 'Writing to flash…',
  flashWarn: 'This writes the panel’s flash memory.',
  flashWarnText: 'Flash memory wears out after many writes, and a write that fails half-way can leave the slot unusable until it is written again. The panel itself keeps working: pick a built-in wallpaper meanwhile. Candela never writes flash on its own.',
  dragHelp: 'Drag the picture to choose what shows. It is sent at {w}×{h} pixels, the panel’s size.',
  uploadTitle: 'Upload a wallpaper to {name}',
  eraseSlot: 'Erase slot',
  erased: 'Flash slot {n} erased',
  notErased: 'Not erased.',
  erasing: 'Erasing…',
  eraseTitle: 'Erase a flash slot of {name}',
  eraseText: 'Erasing writes the panel’s flash memory too. If the panel shows the slot you erase, it switches to built-in wallpaper 1.',
  slotToErase: 'Slot to erase',
  'stage.starting': 'Getting ready',
  'stage.entering_update_mode': 'Switching the panel to update mode',
  'stage.waiting_for_update_mode': 'Waiting for the panel in update mode',
  'stage.connecting': 'Connecting to the panel',
  'stage.reading_info': 'Reading the panel’s flash',
  'stage.erasing': 'Erasing the old firmware',
  'stage.announcing': 'Starting the transfer',
  'stage.writing': 'Writing the new firmware',
  'stage.restarting': 'Restarting the panel',
  'stage.waiting_for_panel': 'Waiting for the panel to come back',
  'stage.done': 'Done',
  'patched.action': 'Install streaming firmware…',
  'patched.title': 'Install streaming firmware on {name}',
  'patched.help': 'The streaming firmware is ASUS’s firmware 0109 with a patch by the community project {link} that lets the panel show live pictures. You make it on this PC with their patcher. That project is third-party: it isn’t from ASUS or Candela.',
  'patched.wrong': 'This is ASUS’s own firmware, not the streaming firmware. To put it back on the panel, use Restore ASUS firmware.',
  'stock.action': 'Restore ASUS firmware…',
  'stock.title': 'Restore ASUS firmware on {name}',
  'stock.help': 'Candela downloads ASUS’s LCD firmware 0109 for the ROG Crosshair X870E Extreme from ASUS and checks it. Or get it from {link} (BIOS & Firmware, LCD firmware), unpack it and pick the .bin file in it.',
  'stock.link': 'ASUS’s support page for the board',
  'stock.wrong': 'This is the streaming firmware, not ASUS’s own. To install it, use Install streaming firmware.',
  streaming: 'Streaming firmware',
  firmwareHelp: 'Rewrites the firmware of the LCD panel itself, not of the motherboard. The streaming firmware is a community patch; ASUS’s firmware 0109 puts the panel back as it came. Candela checks the file first and installs only these two.',
  firmwareLive: 'Candela installed the streaming firmware on this panel, so it shows live dashboards (Dashboard, above), a few pictures a second.',
  firmwareNotLive: 'Live dashboards need the streaming firmware, installed through Candela: the panel can’t tell Candela which firmware it runs, so Candela only knows it when it installed it itself. If you installed it with another tool, install the same file once more here.',
  working: 'Working',
  partsWritten: '{done} of {total} parts written',
  updatingFirmware: 'Updating the LCD panel’s firmware.',
  dontShutDown: 'Don’t shut down or unplug the PC until it is done.',
  stuckName: 'the X870E Extreme’s LCD panel',
  stuck: 'The X870E Extreme’s LCD panel is in update mode.',
  stuckText: 'Its firmware is missing or incomplete, usually after an update that didn’t finish, so the panel stays dark. Your PC and its BIOS aren’t affected. Restore ASUS’s firmware to bring it back.',
  openFolder: 'Open folder',
  downloaded: 'Downloaded {name}.',
  downloadedVersion: 'Downloaded {name}, {version}.',
  savedAs: 'Saved as',
  checksum: 'Checksum',
  openReleases: 'Open the releases page',
  openAsus: 'Open ASUS’s support page',
  notStarted: 'Not started.',
  downloading: 'Downloading…',
  chooseFirmwareAria: 'Choose the firmware file',
  chooseFirmware: 'Choose the .bin file…',
  noFile: 'No file chosen yet.',
  checking: 'Checking {name}…',
  cantInstall: '{name} can’t be installed.',
  notRecognised: 'Candela doesn’t recognise it.',
  described: '{name}: {description}.',
  checkedOk: 'Checked: the right size, checksum and version for this panel.',
  notChecked: 'Not checked.',
  patchedInstalled: 'The streaming firmware is installed.',
  stockInstalled: 'ASUS’s firmware is back on the panel.',
  restarted: 'The panel has restarted with it; Candela drives it again as before.',
  uploadAgain: 'Wallpapers you stored in the panel may need uploading again.',
  patchedToast: 'Streaming firmware installed',
  stockToast: 'ASUS firmware restored',
  updateStopped: 'The update stopped.',
  installPatched: 'Install streaming firmware',
  installStock: 'Restore ASUS firmware',
  updating: 'Updating…',
  warnTitle: 'This rewrites the LCD panel’s firmware.',
  warnPanelOnly: 'It only affects the LCD panel, never the motherboard’s BIOS. The PC keeps working.',
  warnUnplug: 'Don’t unplug, restart or shut down the PC, or let it sleep, while it runs.',
  warnFails: 'If it fails, the panel stays dark in update mode. Restoring ASUS’s firmware from there should bring it back, but only one source says so and nobody has tested it.',
  warnWarranty: 'ASUS may refuse the warranty for a panel whose firmware was changed.',
  warnThirdParty: 'The streaming firmware is third-party code that runs on the panel. Candela hasn’t tested it. Use it at your own risk, without warranty.',
  warnWallpapers: 'The update may clear the wallpapers you stored in the panel.',
  warnArmoury: 'Close Armoury Crate (and any other LCD tool) first.',
  warnGlacial: 'The X870E Glacial’s panel isn’t supported.',
  downloadAsus: 'Download from ASUS',
  or: 'or',
  restoreUses: 'Restore uses this file from ASUS. Choose another .bin file to use that one instead.',
  downloadTool: 'Download the latest release',
  releases: 'Releases on GitHub',
  makeStreaming: 'Make the streaming firmware',
  step1: 'Get ASUS’s firmware 0109,',
  step1Text: 'the patcher’s input. Candela checks it and saves it as ALDR4-S7R7-0109.bin.',
  step2Patcher: 'Get the community’s patcher.',
  step2PatcherText: 'Candela saves it from their newest release unchanged, after checking its published checksum.',
  step3: 'Run their patcher',
  step3Text: 'on ALDR4-S7R7-0109.bin, as the project’s instructions say. Candela doesn’t run it or any of the project’s code.',
  step4: 'Pick the patched file.',
  step4Text: 'Candela checks it before anything is written.',
  agreeRewrite: 'I understand: this rewrites the panel’s firmware.',
  agreeThirdParty: 'I install third-party firmware that Candela hasn’t tested, at my own risk.',
  keepsRunning: 'The panel’s firmware update keeps running; Devices shows how far it is',
  autoTitle: 'Make it on this PC',
  autoButton: 'Download ASUS 0109, patch with X870E-LCD-Tool, check',
  credit: 'The streaming firmware is made by {link}, FireRat666’s project (GPL-3.0). Candela runs their patcher unchanged: it comes with Candela as a separate program.',
  autoHint: 'This only makes the file: nothing is written to the panel. Then tick both boxes below and press Install streaming firmware.',
  'auto.download': 'Download ASUS’s firmware 0109 (or use the copy downloaded before)',
  'auto.patch': 'Patch it with X870E-LCD-Tool',
  'auto.check': 'Check the patched file (SHA-256)',
  'auto.waiting': 'waiting',
  'auto.running': 'running',
  'auto.done': 'done',
  'auto.failed': 'failed',
  autoChecked: 'The patched file is exactly the streaming firmware Candela knows (SHA-256 {sha}).',
  autoReady: 'Ready to install: tick both boxes and press Install streaming firmware.',
  autoStopped: 'Stopped. Nothing was written to the panel.',
  orPick: 'Or pick a patched file you made yourself:',
  noPatcher: 'This Candela has no X870E-LCD-Tool patcher beside it (a development build?), so it can’t make the streaming firmware itself. Make it as below and pick the file.',
});

/** A message with {link} in it, as its text before the link, the link and the text after. */
const withLink = (text, link) => {
  const [before, after = ''] = text.split('{link}');
  return [before, link, after];
};

/** Whether a screen has pixels: a digit display (such as a cooler's) has none, and is 0×0. */
const hasPixels = (info) => num(info.width, 1) > 0 && num(info.height, 1) > 0;
/** A screen's size for its card, or what it is when it has no pixels. */
const sizeText = (info) => (hasPixels(info) ? `${num(info.width)}×${num(info.height)}` : t('digitDisplay'));

/* ═════════════════════════════ LCD screens ═════════════════════════════ */

/** The modes a screen can show: [name, what it does], by mode. */
const LCD_MODES = () => Object.fromEntries(['dashboard', 'hardware_monitor', 'wallpaper', 'flash_image', 'animation', 'device', 'idle', 'off']
  .map((m) => [m, [t(`mode.${m}`), t(`mode.${m}.help`)]]));
const LCD_READINGS = () => ({ 'aio.coolant_temp': [t('reading.coolant'), '°C'], 'aio.pump_rpm': [t('reading.pump'), 'rpm'], 'aio.fan_rpm': [t('reading.fans'), 'rpm'] });
const SUITS_LABEL = () => ({ round: t('suits.round'), square: t('suits.square'), tall: t('suits.tall'), wide: t('suits.wide') });
const lcdUrl = (id) => `/api/lcds/${enc(id)}`;
const patchLcd = (id, body) => api.patch(lcdUrl(id), body);
/** Layout editors left open, and unsaved layout text, by LCD id (kept across redraws). */
const lcdEditorsOpen = new Set();
const lcdDrafts = new Map();
// Layout drafts outlive the page (they come back with it), not the tab.
guardUnsaved((to) => (to === null && lcdDrafts.size ? t('unsaved') : null));

export function lcdModeLabel(l, m) {
  if (m === 'device' && /lianli/.test(l.info?.driver || '')) return t('mode.deviceAio');
  return (LCD_MODES()[m] || [humanize(m)])[0];
}

/** What a card shows apart from live status, to tell when it must be drawn again. */
export const lcdShape = (l) => JSON.stringify([l.name, l.enabled, l.device_off, l.modes, l.unavailable_modes, l.mode_now, l.settings, l.options, l.capabilities, l.info, l.layout_error, l.suits]);

/**
 * Text values a template can show besides the signals (`GET /api/audio`'s
 * `text_catalog`: {media.title} and {media.artist}, the song playing), for the
 * pickers that insert into text.
 */
function textOptions(audio) {
  const texts = isObj(audio?.texts) ? audio.texts : {};
  return (Array.isArray(audio?.text_catalog) ? audio.text_catalog : [])
    .filter((x) => typeof x?.name === 'string' && x.name)
    .map((x) => ({ value: x.name, label: x.description || '', detail: typeof texts[x.name] === 'string' ? texts[x.name] : '', group: t('songPlaying'), text: true }));
}

/** What LCD cards need: signals for the pickers, layout presets, and a way to take fresh views. */
export function lcdContext(signal, replace) {
  const P = { presets: null, signals: null, games: null, audio: null };
  const live = new Set();
  const ctx = {
    signalItems: () => signalOptions(P.signals, P.games),
    /** For text: the song playing too, first. */
    textItems: () => [...textOptions(P.audio), ...signalOptions(P.signals, P.games)],
    values: () => ({ ...(isObj(P.signals?.signals) ? P.signals.signals : {}), ...(isObj(P.audio?.texts) ? P.audio.texts : {}) }),
    unitOf: (name) => (P.signals?.catalog || []).find((c) => c.name === name)?.unit || '',
    /** `GET /api/signals` and `/api/games` as they are, for the designer's data browser. */
    signals: () => P.signals,
    games: () => P.games,
    presets: () => P.presets || [],
    live,
    replace,
    ready: null,
  };
  async function refreshSignals() {
    try {
      // The song playing comes with the sound's status (older services: none).
      const [signals, audio] = await Promise.all([api.get('/api/signals'), apiMaybe('/api/audio').catch(() => null)]);
      P.signals = signals;
      P.audio = audio;
      for (const fn of live) fn();
    } catch { /* pickers show no values meanwhile */ }
  }
  const presets = apiMaybe('/api/lcd/presets').then((p) => { P.presets = Array.isArray(p?.presets) ? p.presets : []; }).catch(() => { P.presets = []; });
  api.get('/api/games').then((g) => { P.games = g; }).catch(() => {});
  ctx.ready = Promise.all([presets, refreshSignals()]).then(() => {
    if (signal.aborted) return;
    let first = true;
    poll(() => { if (first) { first = false; return null; } return refreshSignals(); }, 2000, signal);
  });
  return ctx;
}

/** How a supported screen is connected, in words. */
const connectionOf = (s) => (s.serial ? t('conn.serial') : s.disk ? t('conn.disk') : s.usb_bulk ? t('conn.bulk') : t('conn.hid'));

/**
 * Devices' "Add a device › A screen": the screens Candela drives (`GET
 * /api/supported`), what keeps them closed here (the native drivers off, or the
 * experimental ones), and Rescan, which looks for them and every other device
 * again (`rescan`: the list's, which answers what it found, or null). A screen
 * found is on the Screen tab of the device it is built into, or an entry of its
 * own in Devices.
 * @param {{ rescan: () => Promise<any> }} opts
 */
export function supportedScreensDialog({ rescan }) {
  const here = onThisPc();
  const hints = h('div', { class: 'stack' });
  const listBox = h('div', { class: 'supported' }, h('p', { class: 'help' }, t('loading')));
  const result = h('div', { 'aria-live': 'polite' });
  const rescanBtn = btn(t('rescan'), () => busy(rescanBtn, async () => {
    const r = await rescan();
    if (!isObj(r)) return;
    const notes = Array.isArray(r.notes) ? r.notes : [];
    fill(result, note([
      h('strong', {}, typeof r.lcds === 'number' ? t('rescanFound', { n: r.lcds }) : t('rescanDone')),
      notes.length ? h('ul', {}, notes.map((n) => h('li', {}, n))) : null,
    ], notes.length ? 'warn' : 'ok'));
  }, t('rescanning')), { icon: 'refresh', title: here ? t('rescanTitle') : t('onlyHere'), disabled: !here });
  const closeBtn = btn(t('close'), () => dlg.close());
  closeBtn.autofocus = true;
  const dlg = openDialog({
    heading: t('supported'),
    body: h('div', { class: 'stack' }, hints, result, listBox),
    footer: [closeBtn, rescanBtn],
    wide: true,
    tall: true,
    cls: 'supported-screens',
  });

  loadSupported().then((all) => {
    const rows = (Array.isArray(all) ? all : []).filter((s) => s.type === 'lcd')
      .sort((a, b) => `${a.vendor} ${a.name}`.localeCompare(`${b.vendor} ${b.name}`));
    fill(listBox, rows.length ? [
      h('div', { class: 'dlg-part-head' }, h('h3', {}, t('supportedCount', { n: rows.length }), infoTip(t('supportedText'), t('supported')))),
      h('div', { class: 'table-wrap' }, h('table', { class: 'table', 'aria-label': t('supportedCount', { n: rows.length }) },
        h('thead', {}, h('tr', {}, h('th', {}, t('th.screen')), h('th', {}, t('th.maker')), h('th', {}, 'USB'), h('th', {}, t('th.connection')), h('th', {}, h('span', { class: 'vh' }, t('th.status'))))),
        h('tbody', {}, rows.map((s) => h('tr', {},
          h('td', {}, s.name), h('td', {}, s.vendor),
          h('td', { class: 'tnum' }, `${s.vid}:${s.pid}`),
          h('td', { class: 'muted' }, connectionOf(s)),
          h('td', {}, s.experimental ? badge(t('experimental'), 'warn', { title: t('experimentalTitle') }) : null)))))),
      h('p', { class: 'help' }, t('supportedWindows')),
    ] : h('p', { class: 'help' }, t('noScreens')));
  }).catch((e) => fill(listBox, note(t('supportedFailed', { why: e.message }), 'bad')));

  // What keeps real screens closed here: the native drivers, or the experimental ones.
  api.get('/api/settings').then((st) => {
    const eff = isObj(st?.effective) ? st.effective : {};
    fill(hints,
      eff.hid === false ? note(h('span', {}, ...withLink(t('hidOff'), h('a', { href: '#/settings/pc/hid' }, t('hidOffLink')))), 'warn') : null,
      eff.hid !== false && eff.experimental_drivers === false ? note(h('span', {}, ...withLink(t('experimentalOff'), h('a', { href: '#/modules/experimental' }, t('experimentalOffLink'))))) : null);
  }).catch(() => { /* the hints are optional */ });
  return dlg;
}

/**
 * What a screen can do, in sentences, for its device's About › What Candela
 * does with it.
 * @param {any} l
 * @returns {string[]}
 */
export function lcdCapabilityTexts(l) {
  const caps = l?.capabilities || {};
  const out = [];
  const fps = fmtNum(num(caps.live?.max_fps), 1);
  if (caps.live) out.push(caps.live.format === 'raw' ? t('cap.liveRaw', { fps }) : t('cap.live', { fps, format: String(caps.live.format || '').toUpperCase() }));
  else out.push(t('cap.noLive'));
  if (caps.hw_monitor) out.push(t('cap.hwMonitor', { n: caps.hw_monitor.layouts?.length || 0, label: caps.hw_monitor.label_max_bytes, value: caps.hw_monitor.value_max_bytes }));
  if (caps.builtin_wallpapers && caps.builtin_animations) {
    out.push(t('cap.both', { wallpapers: t('cap.wallpaperCount', { n: caps.builtin_wallpapers }), animations: t('cap.animationCount', { n: caps.builtin_animations }) }));
  } else if (caps.builtin_wallpapers) out.push(t('cap.wallpapers', { n: caps.builtin_wallpapers }));
  else if (caps.builtin_animations) out.push(t('cap.animations', { n: caps.builtin_animations }));
  if (typeof caps.keepalive_ms === 'number') out.push(t('cap.keepalive', { ms: caps.keepalive_ms }));
  for (const n of Array.isArray(caps.notes) ? caps.notes : []) if (n) out.push(String(n));
  return out;
}

/**
 * A screen's ids, for About › For a bug report: `[label, value]`. `own`: a
 * screen of its own, whose id, location and serial are the page's own rows.
 * @param {any} l @param {boolean} [own]
 * @returns {[string, string][]}
 */
export function lcdDetailRows(l, own = false) {
  const info = l?.info || {};
  if (own) return [[t('row.source'), humanize(l.source || 'unknown')]];
  /** @type {[string, string][]} */
  const rows = [[t('row.id'), String(l.id)]];
  if (info.location) rows.push([t('row.location'), String(info.location)]);
  if (info.serial) rows.push([t('row.serial'), String(info.serial)]);
  if (info.firmware) rows.push([t('row.firmware'), String(info.firmware)]);
  rows.push([t('row.screenSource'), humanize(l.source || 'unknown')]);
  return rows;
}

/**
 * A screen's card: what it shows, its settings, values, pictures and flash
 * memory, on its device's Screen tab (or a screen of its own's). `owner`: the
 * device it is built into, whose name it goes by there ("Galahad II LCD
 * screen") rather than its own. What it can do and its ids are in About.
 */
export function lcdCard(l0, ctx, { embedded = false, retry: canRetry = true, owner = null } = {}) {
  let l = l0;
  /** What the card calls the screen: after its device, else by its own name. */
  const who = () => (owner?.name ? t('ownerScreen', { name: owner.name }) : l.name);
  const info = l.info || {};
  const caps = l.capabilities || {};
  const round = info.shape === 'round';
  const tall = num(info.height) > num(info.width) * 1.25;
  const nameId = uid('lcd');
  const el = h('article', { class: ['card', 'lcd-card', !l.enabled && 'off'], 'aria-labelledby': nameId, dataset: { lcd: l.id } });
  // On a device's Screen tab the card "Screen" (what it shows, its brightness,
  // the preview) comes first, and each part after it is a card of its own:
  // its values, pictures, flash memory and options.
  const cards = embedded ? h('div', { class: 'lcd-cards' }, el) : null;
  const cardLive = new Set();
  let pending = 0;
  let editorDet = null;
  /** The layout the values and pictures sections edit together, and how it is saved. */
  let layoutEdit = null;
  /** Draws the designer again in the lighting's colours now. @type {(() => void) | null} */
  let recolourDesigner = null;
  const card = {
    el: cards || el,
    shape: lcdShape(l),
    busy: () => pending > 0,
    adopt(fresh, fromPoll = false) { l = fresh; if (!fromPoll) card.shape = lcdShape(l); },
    updateStatus,
    pollPreview,
    previewEvery,
    destroy,
  };

  /** Closes the screen and opens it afresh (`POST /api/lcds/{id}/reconnect`):
   * one Candela gave up, one whose worker keeps failing, or one whose live
   * pictures stopped after an error. */
  async function tryAgain(button = retryBtn) {
    await busy(button, async () => {
      try {
        const r = await api.post(`/api/lcds/${enc(l.id)}/reconnect`, undefined, { timeout: LONG_TIMEOUT });
        const fresh = isObj(r) && isObj(r.lcd) ? r.lcd : await apiMaybe(`/api/lcds/${enc(l.id)}`);
        if (isObj(fresh)) { card.adopt(fresh); ctx.replace(fresh, false); }
      } catch (e) { reportError(e, t('reconnectFailed')); }
    }, t('reconnecting'));
  }

  /** Sends a change. `redraw` draws the card again from the answer (a new mode, say). */
  async function save(body, { redraw = false, what = t('changeFailed', { name: who() }) } = {}) {
    pending++;
    try {
      const res = await patchLcd(l.id, body);
      if (isObj(res)) {
        // The card shows what was sent already: it takes the answer without being
        // built again, which would throw the user out of the field they type in.
        if (!redraw) card.adopt(res);
        ctx.replace(res, redraw);
      }
      return res;
    } catch (e) {
      reportError(e, what);
      throw e;
    } finally { pending--; }
  }

  /* Head: icon, name, meta, enable switch */
  let enablePending = false;
  const heldBy = l.device_off ? l.device : null;
  const enable = switchInput({
    checked: l.enabled && !heldBy, label: t('use', { name: who() }), disabled: !!heldBy,
    onChange: async (v, input) => {
      if (enablePending) { input.checked = !v; return; }
      enablePending = true;
      input.setAttribute('aria-busy', 'true');
      try {
        await save({ enabled: v }, { redraw: true, what: t(v ? 'turnOnFailed' : 'turnOffFailed', { name: who() }) });
        toast(t(v ? 'turnedOn' : 'turnedOff', { name: who() }), { kind: 'ok' });
      } catch { input.checked = !v; } finally {
        enablePending = false;
        input.removeAttribute('aria-busy');
      }
    },
  });
  enable.dataset.role = 'enable';
  el.append(h('header', { class: 'card-head' },
    h('div', { class: 'card-title' },
      h('div', { class: 'name-row' }, h('h3', { class: 'dev-name', id: nameId, title: who() }, embedded ? t('screen') : l.name)),
      // On a device's page the driver's name is in About, for a bug report.
      h('div', { class: 'meta' }, embedded ? `${hasPixels(info) ? t('pixels', { w: num(info.width), h: num(info.height) }) : t('digitDisplayMeta')}${round ? t('roundSuffix') : ''}`
        : `${sizeText(info)}${round ? t('roundSuffix') : ''}${info.driver ? t('driverSuffix', { driver: info.driver }) : ''}`)),
    h('div', { class: 'card-tools' }, enable)));

  /* Status line */
  const stateBadge = h('span');
  const fpsEl = h('span', { class: 'num' });
  /** The lighting's colours the dashboard shows now (see coloursRows), and what they were last. */
  const litDots = h('span', { class: 'dz-theme-dots', dataset: { role: 'lit-now' }, hidden: true });
  let litSeen = '';
  const framesEl = h('span', { class: 'num' });
  const readingsEl = h('span', { class: 'lcd-readings' });
  const errEl = h('p', { class: 'dev-error', hidden: true });
  // Given up, failing, or its live pictures stopped: reconnecting opens it afresh.
  const retryBtn = btn(t('reconnect'), () => tryAgain(), { sm: true, icon: 'refresh', title: onThisPc() ? t('reconnectTitle') : t('onlyHere'), disabled: !onThisPc() });
  // The ASUS motherboard panel's tries: the count starts over, by the same way.
  const tryBtn = btn(t('tryAgain'), () => tryAgain(tryBtn), { sm: true, icon: 'refresh', title: onThisPc() ? null : t('onlyHere'), disabled: !onThisPc() });
  const notesEl = h('ul', { class: 'lcd-notes', hidden: true });
  el.append(h('div', { class: 'dev-status' }, stateBadge, fpsEl, framesEl, readingsEl), errEl, notesEl);
  // Its context menu (kit/menu.js): on or off as its switch, Reconnect while it shows, its name.
  setActions(el, { name: who, items: () => [
    { label: enable.checked ? t('menuTurnOff') : t('menuTurnOn'), icon: 'power', disabled: enable.disabled, run: () => enable.click() },
    ...(retryBtn.isConnected ? [{ label: t('reconnect'), icon: 'refresh', disabled: retryBtn.disabled, run: () => tryAgain() }] : []),
    ...(tryBtn.isConnected ? [{ label: t('tryAgain'), icon: 'refresh', disabled: tryBtn.disabled, run: () => tryAgain(tryBtn) }] : []),
    copyName(who()),
  ] });
  if (heldBy) el.append(note(t('heldOff', { name: heldBy.name }), 'warn'));
  if (l.capabilities?.stops_readings) el.append(note(t('stopsReadings'), 'warn'));

  /* Preview */
  const pic = new LivePicture({ label: t('shows', { name: who() }) });
  const emptyEl = h('div', { class: 'lcd-empty' });
  const screen = h('div', { class: ['lcd-screen', round && 'round', tall && 'tall'], style: { aspectRatio: hasPixels(info) ? `${num(info.width, 1)} / ${num(info.height, 1)}` : '3 / 1' } }, pic.el, emptyEl);
  const caption = h('p', { class: 'lcd-caption' });
  const main = h('div', { class: 'lcd-main' });
  el.append(h('div', { class: 'lcd-body' }, h('div', { class: 'lcd-side' }, screen, caption), main));

  let visible = true;
  const io = 'IntersectionObserver' in window ? new IntersectionObserver((es) => { visible = es.some((e) => e.isIntersecting); }) : null;
  io?.observe(screen);
  let etag = null, inflight = false, hadPreview = false, gone = false;
  async function pollPreview() {
    if (!visible || inflight || !l.enabled || !l.status?.preview) return;
    inflight = true;
    try {
      const res = await fetch(`${lcdUrl(l.id)}/preview`, { cache: 'no-store', headers: etag ? { 'If-None-Match': etag } : {} });
      if (res.status === 304) return;
      if (!res.ok || res.status === 204) { etag = null; hadPreview = false; showPlaceholder(); return; }
      const blob = await res.blob();
      // Turned off, or the card replaced, while it was being fetched.
      if (gone || !l.enabled || !l.status?.preview) return;
      // One that can't be shown is fetched again.
      const shown = await pic.show(blob);
      etag = shown ? res.headers.get('ETag') : null;
      if (!shown) return;
      hadPreview = true;
      emptyEl.hidden = true;
    } catch { /* offline: the connection badge shows it */ } finally { inflight = false; }
  }
  /**
   * Milliseconds between two fetches of the preview: the screen's frame rate (as
   * a dashboard window fetches, 2 to 30 a second) while it shows a live picture,
   * once a second otherwise.
   */
  function previewEvery() {
    const st = l.status || {};
    if (!l.enabled || !st.preview || st.state !== 'running') return 1000;
    const s = l.settings || {};
    return fetchEvery(typeof s.fps === 'number' ? s.fps : st.fps);
  }
  function destroy() {
    gone = true;
    io?.disconnect();
    pic.clear();
    for (const fn of cardLive) ctx.live.delete(fn);
  }

  function placeholderContent() {
    const st = l.status || {};
    const s = l.settings || {};
    if (heldBy) return [h('b', {}, t('offWith', { name: heldBy.name })), h('span', {}, t('offWithText'))];
    if (!l.enabled) return [h('b', {}, t('offInCandela')), h('span', {}, t('leftToDevice'))];
    if (st.state === 'starting') return [h('b', {}, t('starting')), h('span', {}, (caps.notes || []).find((n) => /start-up/i.test(n)) || t('waking'))];
    if (st.state === 'stopping') return [h('b', {}, t('handingBack'))];
    if (handBackOf(l)) return [h('b', {}, t('handedBack')), h('span', {}, t('handedBackText'))];
    // Why, and the tries, are in the status above.
    if (screenTries(l)) return [h('b', {}, t('triesNoPicture'))];
    if (st.state === 'error' && st.gave_up) return [h('b', {}, t('gaveUp')), h('span', {}, t('gaveUpText'))];
    if (st.state === 'error') return [h('b', {}, t('notRunning')), h('span', {}, t('notRunningText'))];
    if (st.state === 'stopped') return [h('b', {}, t('stopped'))];
    // What it shows, which isn't what was chosen while it can't show that.
    const unsure = Array.isArray(st.unsure_slots) ? st.unsure_slots : [];
    if ((l.mode_now || s.mode) === 'flash_image' && unsure.includes(num(s.flash_slot))) {
      return [h('b', {}, t('wallpaperN', { n: 1 })), h('span', {}, t('slotUnsure', { n: num(s.flash_slot) + 1 }))];
    }
    switch (l.mode_now || s.mode) {
      case 'hardware_monitor': {
        const slots = Array.isArray(st.slots) ? st.slots : [];
        const n = (caps.hw_monitor?.layouts || []).find((x) => x.id === s.hw_monitor?.layout)?.slots || slots.length;
        return [h('ul', { class: 'lcd-slots', 'aria-label': t('slotsSent') }, slots.slice(0, n).map((x) => h('li', {}, h('span', {}, x.label || ' '), h('b', {}, x.value || ' ')))),
          h('span', { class: 'lcd-note' }, t('slotsNote'))];
      }
      case 'wallpaper': return [h('b', {}, t('wallpaperN', { n: num(s.wallpaper) + 1 })), h('span', {}, t('byPanel'))];
      case 'animation': return [h('b', {}, t('animationN', { n: num(s.animation) + 1 })), h('span', {}, t('byPanel'))];
      case 'flash_image': return [h('b', {}, t('flashSlotN', { n: num(s.flash_slot) + 1 })), h('span', {}, t('fromFlash'))];
      case 'device': return [h('b', {}, lcdModeLabel(l, 'device')), h('span', {}, t('noPictures'))];
      case 'idle': return [h('b', {}, t('leftAsIs')), h('span', {}, t('sendsNothing'))];
      case 'off': return [h('b', {}, t('screenOff'))];
      default: return [h('b', {}, t('waiting'))];
    }
  }
  function showPlaceholder() {
    pic.clear();
    emptyEl.hidden = false;
    fill(emptyEl, placeholderContent());
  }

  let flashNote = null;
  function updateStatus() {
    const st = l.status || {};
    if (flashNote) {
      const unsure = Array.isArray(st.unsure_slots) ? st.unsure_slots : [];
      const says = unsure.join(',');
      if (flashNote.dataset.says !== says) {
        fill(flashNote, unsure.map((n) => note(t('slotUnsureNote', { n: num(n) + 1 }), 'warn')));
        flashNote.dataset.says = says;
      }
    }
    let [label, kind] = STATE_BADGE[st.state] || [humanize(st.state || 'unknown'), ''];
    if (st.state === 'stopping') [label, kind] = [t('stopping'), ''];
    if ((!l.enabled || heldBy) && st.state !== 'stopping') [label, kind] = [t('turnedOffBadge'), ''];
    const handed = l.enabled && !heldBy && st.state !== 'stopping' ? handBackOf(l) : null;
    if (handed) [label, kind] = [t('handedBack'), ''];
    if (st.flashing) [label, kind] = [t('writingFlash'), 'warn'];
    if (st.gave_up && st.state === 'error' && l.enabled && !heldBy) [label, kind] = [t('stopped'), 'bad'];
    const tries = heldBy ? null : screenTries(l);
    if (tries) [label, kind] = [tries.stopped ? t('stopped') : t('tryOf', { n: tries.count, limit: tries.limit }), 'warn'];
    fill(stateBadge, badge(label, kind, { title: handed ? handBackText(handed) : undefined }));
    // On a device's page the header has its state: the screen's shows only when it says more.
    stateBadge.hidden = embedded && !st.flashing && !(st.gave_up && st.state === 'error') && st.state !== 'error' && !tries;
    const showFps = l.enabled && !tries && st.state === 'running' && (l.mode_now || l.settings?.mode) === 'dashboard' && typeof st.fps === 'number';
    fpsEl.hidden = !showFps;
    if (showFps) fill(fpsEl, h('b', {}, fmtFixed(st.fps)), ' fps');
    framesEl.hidden = !(l.enabled && !tries && caps.live && typeof st.frames === 'number' && st.frames > 0);
    if (!framesEl.hidden) framesEl.textContent = t('frames', { n: st.frames, count: formatNumber(st.frames) });
    // Built into a device, its readings are the chips of the device's header.
    const readings = isObj(st.readings) && !owner ? Object.entries(st.readings) : [];
    fill(readingsEl, readings.map(([k, v]) => {
      const [name, unit] = LCD_READINGS()[k] || [k, ''];
      return h('span', { title: t('signal', { name: k }) }, `${name} `, h('b', { class: 'num' }, fmtValue(v, unit)), unit ? ` ${unit}` : '');
    }));
    // The note under the mode says this one, with what to do about it.
    const told = !!st.error && st.error === screenNeeds(l)?.text;
    errEl.hidden = !tries && (!st.error || told);
    const retry = canRetry && (st.state === 'error' || st.live_stopped === true) && !st.flashing && l.enabled && !heldBy && !handBackOf(l);
    errEl.classList.toggle('warn', !!tries);
    if (tries) {
      // Drawn again only when it says something else: the button may have the focus.
      const says = `${tries.reason} ${tries.stopped}`;
      if (errEl.dataset.says !== says) {
        fill(errEl, h('span', {}, triesText(tries)), tryBtn,
          tries.reason === 'armoury_crate' ? h('a', { href: '#/settings/pc/programs' }, t('otherPrograms')) : null);
        errEl.dataset.says = says;
      }
    } else {
      delete errEl.dataset.says;
      fill(errEl, h('span', {}, retry ? `${deviceError(st.error)} ` : deviceError(st.error)), retry ? retryBtn : null);
    }
    const notes = Array.isArray(st.notes) ? st.notes : [];
    notesEl.hidden = !notes.length;
    if (notesEl.childElementCount !== notes.length) fill(notesEl, notes.map((n) => h('li', {}, n)));
    if (!l.enabled || !st.preview || !hadPreview) {
      if (!st.preview || !l.enabled) { hadPreview = false; etag = null; }
      showPlaceholder();
    }
    const s = l.settings || {};
    caption.textContent = !l.enabled || st.state !== 'running' ? ''
      : st.preview && caps.live ? (s.mode === 'dashboard' && typeof s.fps === 'number' ? t('livePictureFps', { fps: fmtNum(s.fps, 1) }) : t('livePicture'))
        : st.preview ? t('virtualPicture')
          : (l.mode_now || s.mode) === 'hardware_monitor' ? t('noLivePicture') : '';
    // The lighting's colours changed: the dots and the designer show the new ones.
    const lit = JSON.stringify(st.lighting ?? null);
    if (lit !== litSeen) {
      litSeen = lit;
      showLit();
      recolourDesigner?.();
    }
  }

  /* Settings */
  const form = h('div', { class: 'form' });
  main.append(form);
  if (l.source === 'window') {
    main.append(windowSection(l, {
      here: onThisPc(),
      onChanged: () => api.get(lcdUrl(l.id)).then((fresh) => ctx.replace(fresh, true)).catch(() => {}),
      // Gone from the list first, so Devices doesn't open it again as the one seen last.
      onRemoved: () => { loadLcds(true).catch(() => null).then(() => { location.hash = '#/devices'; }); },
    }));
  }
  const s = l.settings || {};
  // Modes it can't show now stay in the choice, where they would be: the one the
  // user chose, and a dashboard its firmware can bring.
  const lacking = Array.isArray(l.unavailable_modes) ? l.unavailable_modes : [];
  const order = Object.keys(LCD_MODES());
  const modes = [...(Array.isArray(l.modes) ? l.modes : []), ...lacking.map((u) => u.mode)].sort((a, b) => order.indexOf(a) - order.indexOf(b));
  if (modes.length) {
    const opts = modes.map((m) => ({ value: m, label: lcdModeLabel(l, m) }));
    const onMode = (m) => save({ mode: m }, { redraw: true }).catch(() => redrawLater());
    const ctl = opts.length <= 3 ? segmented({ options: opts, value: s.mode, label: t('modeLabel'), onChange: onMode })
      : selectInput({ options: opts, value: s.mode, label: t('modeLabel'), onChange: onMode });
    ctl.dataset.role = 'mode';
    const help = [(LCD_MODES()[s.mode] || ['', ''])[1], s.mode === l.default_mode ? t('isDefault') : ''].filter(Boolean).join(' ');
    append(form, formRow(t('showsRow'), ctl, help));
    if (l.enabled) for (const u of lacking) form.append(needsNote(u, ctl));
    if (modes.includes('idle') && info.driver === 'lianli_usb_lcd') {
      form.append(h('div', { class: 'full' }, note(t('lianliNote'), 'warn')));
    }
  }
  function redrawLater() { ctx.replace(l, true); }

  /** What a mode the screen can't show now needs, and the action that brings it. @param {any} u @param {HTMLElement} ctl the mode choice */
  function needsNote(u, ctl) {
    const chosen = u.mode === s.mode;
    const here = onThisPc();
    const id = uid('needs');
    const text = h('span', { id }, chosen ? needsText(u) : t('modeNeeds', { mode: lcdModeLabel(l, u.mode), needs: needsText(u) }));
    if (chosen) {
      ctl.classList.add('needs');
      ctl.setAttribute('aria-describedby', id);
    }
    return h('div', { class: 'full lcd-needs', dataset: { role: 'mode-needs', mode: u.mode } }, note([text,
      u.needs === 'streaming_firmware' && l.firmware_update
        ? btn(FIRMWARE_KINDS().patched.action, () => panelFirmwareDialog({ lcd: l.id, mode: 'normal' }, 'patched', who()), { sm: true, icon: 'upload', disabled: !here, title: here ? null : t('onlyHere') })
        : null], 'warn'));
  }

  /**
   * A part of the screen's settings: a section of the card, or on a device's
   * Screen tab a card of its own, titled by the section's heading (with what
   * stood beside it, a reset or a count, in the card's head).
   * @param {Node} sec
   */
  function part(sec) {
    if (!cards || !(sec instanceof HTMLElement)) { main.append(sec); return; }
    const row = sec.querySelector(':scope > .row-between');
    const title = (row || sec).querySelector(':scope > h3.sec-title');
    if (!title) { main.append(sec); return; }
    const beside = row ? [...row.children].filter((c) => c !== title) : [];
    (row || title).remove();
    const c = /** @type {any} */ (h('cd-card', { class: ['lcd-part', ...sec.classList].join(' '), dataset: { part: 'screen-part', ...(sec.dataset.role ? { role: sec.dataset.role } : {}) } }, ...sec.childNodes));
    c.heading = title.textContent.trim();
    c.level = 3;
    if (beside.length) c.actions = beside;
    cards.append(c);
  }

  // Its settings are there to change also while it can't be shown.
  const dashLive = caps.live || lacking.find((u) => u.mode === 'dashboard');
  if (s.mode === 'dashboard' && dashLive) dashboardSection();
  if (s.mode === 'hardware_monitor' && caps.hw_monitor) monitorSection();
  if (s.mode === 'wallpaper' && caps.builtin_wallpapers) {
    append(form, formRow(t('wallpaper'), choiceOf('wallpaper', caps.builtin_wallpapers, (i) => t('wallpaperN', { n: i + 1 }), t('wallpaper'))));
  }
  if (s.mode === 'animation' && caps.builtin_animations) {
    append(form, formRow(t('animation'), choiceOf('animation', caps.builtin_animations, (i) => t('animationN', { n: i + 1 }), t('animation'))));
  }
  if (s.mode === 'flash_image' && caps.flash_images) {
    append(form, formRow(t('slot'), choiceOf('flash_slot', caps.flash_images.slots, (i) => t('slotN', { n: i + 1 }), t('flashSlot')), t('slotHelp')));
  }
  function choiceOf(key, n, label, name) {
    const sel = selectInput({
      options: Array.from({ length: n }, (_, i) => ({ value: i, label: label(i) })), value: num(s[key]), label: name,
      onChange: (v) => save({ [key]: Number(v) }).catch(() => { sel.value = String(num(l.settings?.[key])); }),
    });
    sel.dataset.role = key;
    return sel;
  }

  if (caps.brightness && l.enabled) {
    const panelLike = !!caps.hw_monitor;
    const cur = l.settings?.brightness;
    const unset = h('span', { class: 'help' }, typeof cur === 'number' ? '' : t('brightnessUnset'));
    const send = debounce((v) => save({ brightness: Math.round(v) }).then(() => { unset.textContent = ''; }).catch(() => {}), panelLike ? 900 : 400);
    const f = fader({ value: typeof cur === 'number' ? cur : 100, min: 0, max: 100, step: 1, unit: '%', label: t('brightnessOf', { name: who() }), onInput: (v) => send(v) });
    f.range.dataset.role = 'brightness';
    append(form, formRow(t('brightness'), h('div', { class: 'stack' }, f.el, unset),
      panelLike ? t('brightnessPanel') : null));
  }

  function dashboardSection() {
    const presets = ctx.presets();
    const cur = s.layout;
    const curId = typeof cur === 'string' ? cur : null;
    const grid = h('div', { class: 'preset-grid', role: 'group', 'aria-label': t('layouts') });
    const others = h('div', { class: 'preset-grid', role: 'group', 'aria-label': t('otherLayouts') });
    const tile = (p) => h('button', {
      type: 'button', class: 'preset', 'aria-pressed': String(p.id === curId), dataset: { role: `preset-${p.id}` },
      title: layoutName(p.description || ''), onclick: () => pick(p),
    }, h('span', { class: 'preset-name' }, layoutName(p.name)), h('span', { class: 'preset-sub' }, SUITS_LABEL()[p.suits] || humanize(p.suits || '')));
    for (const p of presets) (p.suits === l.suits ? grid : others).append(tile(p));
    if (isObj(cur)) {
      grid.append(h('button', { type: 'button', class: 'preset', 'aria-pressed': 'true', dataset: { role: 'preset-custom' }, onclick: () => openEditor() },
        h('span', { class: 'preset-name' }, layoutName(cur.name || '') || t('customLayout')), h('span', { class: 'preset-sub' }, t('yourLayout'))));
    }
    async function pick(p) {
      if (p.id === curId) return;
      if (isObj(cur) || lcdDrafts.has(l.id)) {
        const ok = await confirmDialog({ title: t('useLayout', { name: layoutName(p.name) }), message: t('useLayoutText'), confirm: t('replaceLayout') });
        if (!ok) return;
      }
      lcdDrafts.delete(l.id);
      save({ layout: p.id }, { redraw: true }).catch(() => {});
    }
    const pickers = h('div', { class: 'stack' }, grid);
    if (others.childElementCount) {
      pickers.append(h('details', { class: 'more' }, h('summary', {}, icon('chev'), t('otherLayouts')),
        h('div', { class: 'more-body stack' }, others, h('p', { class: 'help' }, t('otherLayoutsHelp')))));
    }
    if (l.layout_error) pickers.prepend(note([h('strong', {}, t('layoutError')), h('span', {}, l.layout_error)], 'bad'));
    append(form, formRow(t('layout'), pickers));
    append(form, coloursRows());
    const live = dashLive;
    const maxFps = Math.max(1, Math.floor(num(live.max_fps, 10)));
    const sendFps = debounce((v) => save({ fps: v }).catch(() => {}), 350);
    const f = fader({ value: num(s.fps, 10), min: 1, max: maxFps, step: 1, unit: 'fps', label: t('fpsLabel'), onInput: (v) => sendFps(Math.round(v)) });
    f.range.dataset.role = 'fps';
    append(form, formRow(t('fps'), f.el, t('fpsHelp', { fps: fmtNum(live.default_fps, 1) })));
    append(form, sizeRows());
    if (l.oled || l.source === 'window') {
      const care = switchInput({ checked: !!s.burn_in, label: t('burnIn'), onChange: (on) => save({ burn_in: on }).catch(() => {}) });
      care.dataset.role = 'burn-in';
      append(form, formRow(t('burnIn'), care, t('burnInHelp')));
    }
    layoutEdit = editTarget();
    part(designSection());
    const values = valuesSection();
    // The layout's own editor goes with its values.
    if (cards) values.append(layoutEditor());
    part(values);
    part(picturesSection());
    part(turnSection());
    part(rulesSection());
    if (!cards) main.append(layoutEditor());
  }

  /**
   * The layout the designer, the values and the pictures edit together: a copy of
   * the screen's, saved as it changes. A change to a built-in layout saves the
   * user's own copy of it. The layout as JSON follows it while it has no changes
   * of its own; once it has, the other parts are held until they are applied or
   * reverted. None while the JSON below has changes not applied as the card is drawn.
   */
  function editTarget() {
    const cur = l.settings?.layout;
    const preset = typeof cur === 'string' ? ctx.presets().find((p) => p.id === cur) : null;
    const base = preset ? preset.layout : isObj(cur) ? cur : null;
    if (!base || lcdDrafts.has(l.id)) return null;
    const work = clone(base);
    if (preset) work.name = ownLayout(preset.name);
    // The first change to a built-in layout makes it the user's own: the card is built
    // again to show that; changes to their own layout need nothing redrawn.
    const saveSoon = debounce(() => save({ layout: work }, { redraw: !!preset, what: t('valuesFailed', { name: who() }) }).catch(() => {}), 300);
    /** What shows the layout, to draw again when another part changed it. @type {Map<string, () => void>} */
    const views = new Map();
    const changedBy = (part2) => { for (const [k, fn] of views) if (k !== part2) fn(); };
    const send = () => { saveSoon(); views.get('json')?.(); };
    /** The parts that change the layout, held while the JSON has a draft. @type {Map<string, (on: boolean) => void>} */
    const holds = new Map();
    let held = false;
    const hold = (on) => {
      if (held === on) return;
      held = on;
      for (const fn of holds.values()) fn(on);
    };
    return { work, send, preset, views, changedBy, holds, hold };
  }

  /**
   * Holds `nodes` (a part that changes the layout) while the JSON has a draft:
   * they can't be used, and `noteEl`, when given, says why.
   * @param {Element[]} nodes @param {HTMLElement | null} [noteEl]
   */
  function holder(nodes, noteEl = null) {
    return (/** @type {boolean} */ on) => {
      if (noteEl) noteEl.hidden = !on;
      for (const x of nodes) { /** @type {HTMLElement} */ (x).inert = on; x.classList.toggle('lcd-held', on); }
    };
  }

  /** The screen designer: the layout drawn at the screen's proportions, to arrange. */
  function designSection() {
    const cur = l.settings?.layout;
    if (!isObj(cur) && typeof cur !== 'string') return document.createDocumentFragment();
    const d = lcdDesigner({
      work: layoutEdit?.work || {}, key: l.id, name: who(), blocked: !layoutEdit,
      screen: { w: num(info.width, 480), h: num(info.height, 480), round },
      changed: () => layoutEdit?.send(),
      onStructure: () => layoutEdit?.changedBy('designer'),
      signalItems: ctx.signalItems, textItems: ctx.textItems, unitOf: ctx.unitOf, values: ctx.values,
      signals: ctx.signals, games: ctx.games,
      picture: () => (l.status?.preview ? pic : null),
      // The screen draws the layout zoomed and its text grown: the designer too.
      scale: () => ({ zoom: num(l.settings?.zoom, 100) / 100, text: num(l.settings?.text_size, 100) / 100 }),
      // And in the lighting's colours, as its status says them.
      lighting: () => (isObj(l.settings?.lighting) ? { now: isObj(l.status?.lighting) ? l.status.lighting : null } : null),
    });
    if (layoutEdit) {
      layoutEdit.views.set('designer', d.refresh);
      layoutEdit.holds.set('designer', d.hold);
    }
    recolourDesigner = d.recolour;
    return d.el;
  }

  /**
   * The dashboard's colours: its layout's own or the lighting's (its own device's,
   * all devices' or another one's), maybe with the lights as its background.
   */
  function coloursRows() {
    const cur = isObj(s.lighting) ? s.lighting : null;
    const from = cur ? String(cur.from || 'own') : 'own', behind = !!cur?.background;
    const kind = segmented({
      label: t('coloursLabel'), value: cur ? 'lighting' : 'layout',
      options: [{ value: 'layout', label: t('colours.layout') }, { value: 'lighting', label: t('colours.lighting') }],
      onChange: (v) => save({ lighting: v === 'lighting' ? { from, background: behind } : null }, { redraw: true }).catch(() => kind.set(cur ? 'lighting' : 'layout')),
    });
    kind.dataset.role = 'colours';
    litDots.title = t('coloursNow');
    const rows = [formRow(t('colours'), h('div', { class: 'inline' }, kind, litDots), t('coloursHelp'))];
    showLit();
    if (!cur) return rows;
    const ownId = l.device?.id || null;
    // Its own device is "own"; one this PC doesn't have shows as such until devices are known.
    const picker = h('div', { class: 'stack' });
    const drawFrom = () => {
      const lit = (store.devices || []).filter((d) => d.id !== ownId && deviceLedCount(d) > 0);
      const value = from === ownId || (from === 'own' && !ownId) ? (ownId ? 'own' : 'all') : from;
      const known = value === 'own' || value === 'all' || lit.some((d) => d.id === value);
      const options = [
        ...(ownId ? [{ value: 'own', label: t('fromOwn', { name: l.device.name || ownId }) }] : []),
        { value: 'all', label: t('fromAll') },
        ...lit.map((d) => ({ value: d.id, label: d.name || d.id })),
        ...(known || !store.devices ? [] : [{ value, label: t('fromGone', { id: value }) }]),
      ];
      const sel = selectInput({ options, value, label: t('lightingFromLabel'), onChange: (v) => save({ lighting: { from: v, background: behind } }, { redraw: true }).catch(() => { sel.value = value; }) });
      sel.dataset.role = 'lighting-from';
      fill(picker, sel, !known && store.devices ? h('p', { class: 'help' }, t('fromGoneHelp')) : null);
    };
    drawFrom();
    if (!store.devices) loadDevices().then(() => { if (picker.isConnected) drawFrom(); }).catch(() => {});
    const bg = switchInput({
      checked: behind, label: t('lightsBehindLabel'),
      onChange: (on) => save({ lighting: { from, background: on } }, { redraw: true }).catch(() => { bg.checked = !on; }),
    });
    bg.dataset.role = 'lighting-background';
    rows.push(formRow(t('lightingFrom'), picker, t('fromHelp')), formRow(t('lightsBehind'), bg, t('lightsBehindHelp')));
    return rows;
  }

  /** The two colours the screen shows now, beside the choice. */
  function showLit() {
    const lit = isObj(l.settings?.lighting) && isObj(l.status?.lighting) ? l.status.lighting : null;
    litDots.hidden = !lit;
    if (lit) fill(litDots, h('i', { style: { background: lit.accent } }), h('i', { style: { background: lit.secondary } }));
  }

  /** Zoom and text size: for small screens, and frames that hide the edges. */
  function sizeRows() {
    const zoom = num(s.zoom, 100), text = num(s.text_size, 100);
    const sendZoom = debounce((v) => save({ zoom: v }).catch(() => {}), 350);
    const sendText = debounce((v) => save({ text_size: v }).catch(() => {}), 350);
    // The designer follows at once; the screen once the value is sent.
    const shownAs = (/** @type {string} */ k, /** @type {number} */ v) => { l.settings = { ...l.settings, [k]: v }; layoutEdit?.views.get('designer')?.(); };
    const zf = fader({ value: zoom, min: 50, max: 200, step: 5, unit: '%', label: t('zoomLabel'), onInput: (v) => { shownAs('zoom', Math.round(v)); sendZoom(Math.round(v)); } });
    zf.range.dataset.role = 'zoom';
    const tf = fader({ value: text, min: 50, max: 250, step: 5, unit: '%', label: t('textSizeLabel'), onInput: (v) => { shownAs('text_size', Math.round(v)); sendText(Math.round(v)); } });
    tf.range.dataset.role = 'text-size';
    const reset = zoom !== 100 || text !== 100
      ? btn(t('asDesigned'), () => save({ zoom: null, text_size: null }, { redraw: true }).catch(() => {}), { sm: true, ghost: true, icon: 'reset', title: t('asDesignedTitle') })
      : null;
    return [
      formRow(t('zoom'), reset ? h('div', { class: 'inline grow-first' }, zf.el, reset) : zf.el, t('zoomHelp')),
      formRow(t('textSize'), tf.el, t('textSizeHelp')),
    ];
  }

  /**
   * The values the dashboard shows, each with a sensor picker, so changing what a
   * screen shows needs no JSON. A change to a built-in layout saves a copy of it.
   */
  function valuesSection() {
    const cur = l.settings?.layout;
    const sec = h('section', { class: 'lcd-sec stack' }, h('h3', { class: 'sec-title' }, t('values')));
    if (!isObj(cur) && typeof cur !== 'string') return sec;
    if (!layoutEdit) {
      if (lcdDrafts.has(l.id)) sec.append(note(t('draftNote'), 'warn'));
      return sec;
    }
    const { work, preset } = layoutEdit;
    const send = () => { layoutEdit.send(); layoutEdit.changedBy('values'); };
    const KIND = { ring: t('kind.ring'), bar: t('kind.bar'), value: t('kind.value'), sparkline: t('kind.sparkline'), text: t('kind.text') };
    let updaters = [];
    const rows = h('div', { class: 'lcd-values' });
    const helpEl = h('p', { class: 'help' }, preset ? t('valuesHelpPreset', { name: layoutName(preset.name) }) : t('valuesHelp'));
    const empty = h('p', { class: 'help' }, t('noValues'));
    const live = () => updaters.forEach((u) => u());
    cardLive.add(live);
    ctx.live.add(live);
    /** The rows, from the elements as they are now (the designer may have changed them). */
    const drawRows = () => {
      if (sec.contains(document.activeElement) && rows.childElementCount) return;
      updaters = [];
      fill(rows);
      rowsFor(work, rows, updaters, send, KIND);
      const none = !rows.childElementCount;
      rows.hidden = none;
      helpEl.hidden = none;
      empty.hidden = !none;
    };
    layoutEdit.views.set('values', drawRows);
    const heldNote = note(t('draftNote'), 'warn');
    heldNote.hidden = true;
    layoutEdit.holds.set('values', holder([rows], heldNote));
    sec.append(heldNote, rows, helpEl, empty);
    drawRows();
    return sec;
  }

  /** A row with a sensor picker (or the text) for each value of the layout. */
  function rowsFor(work, rows, updaters, send, KIND) {
    (Array.isArray(work.elements) ? work.elements : []).forEach((e, i) => {
      if (!isObj(e)) return;
      const kind = KIND[e.type] || humanize(e.type || 'element');
      const what = e.label ? t('kindLabeled', { kind, label: e.label }) : kind;
      if (typeof e.value === 'string' && ['ring', 'bar', 'value', 'sparkline'].includes(e.type)) {
        const input = h('input', { type: 'text', value: e.value, placeholder: t('pickValue'), 'aria-label': t('valueAria', { what, i: i + 1 }), dataset: { role: `value-${i}` } });
        const now = h('span', { class: 'lcd-value-now' });
        const update = () => {
          const items = ctx.signalItems();
          const it = items.find((x) => x.value === e.value);
          const v = ctx.values()[e.value];
          const unit = it?.unit || ctx.unitOf(e.value);
          fill(now, h('span', { class: 'lcd-value-name' }, signalTitle(items, e.value)),
            h('b', { class: 'num' }, typeof v === 'number' ? `${fmtValue(v, unit)}${unit ? ` ${unit}` : ''}` : t('noValue')));
        };
        const field = signalField(input, ctx.signalItems, { onPick: (it) => { useSignal(e, it); update(); send(); } });
        input.addEventListener('change', () => {
          const name = input.value.trim();
          if (name && name !== e.value) { useSignal(e, { value: name }); update(); send(); }
        });
        updaters.push(update);
        update();
        const label = e.type === 'value'
          ? h('input', { type: 'text', class: 'lcd-value-label', value: e.label || '', placeholder: t('label'), spellcheck: 'false', 'aria-label': t('labelOf', { what }),
            dataset: { role: `label-${i}` }, onchange: (ev) => { e.label = ev.target.value; send(); } })
          : null;
        rows.append(h('div', { class: 'lcd-value' }, h('span', { class: 'lcd-value-what', title: t('elementN', { i: i + 1 }) }, what), field.el, label, now));
      } else if (e.type === 'text' && typeof e.text === 'string') {
        const input = h('input', { type: 'text', value: e.text, spellcheck: 'false', 'aria-label': t('textN', { i: i + 1 }), dataset: { role: `text-${i}` } });
        const now = h('span', { class: 'lcd-value-now' });
        const update = () => fill(now, h('b', {}, fillTemplate(e.text, ctx.values()) || ' '));
        // Saved when the field is left (or Enter), so typing isn't interrupted.
        const edited = () => { e.text = input.value; update(); };
        input.addEventListener('input', edited);
        input.addEventListener('change', () => { edited(); send(); });
        updaters.push(update);
        update();
        rows.append(h('div', { class: 'lcd-value' }, h('span', { class: 'lcd-value-what', title: t('elementN', { i: i + 1 }) }, t('kind.text')), input,
          signalInserter(input, () => { edited(); send(); }), now));
      }
    });
  }

  /** Pictures behind the dashboard and on it, in the same layout as the values. */
  function picturesSection() {
    if (!layoutEdit) return document.createDocumentFragment();
    const { work, send } = layoutEdit;
    const sec = lcdPictureSection({
      layout: work, changed: () => { send(); layoutEdit.changedBy('pictures'); }, presets: ctx.presets(), song: () => String(ctx.values()['media.title'] || ''), name: who(),
    });
    layoutEdit.views.set('pictures', () => sec.refresh?.());
    layoutEdit.holds.set('pictures', holder([...sec.children].filter((x) => !x.matches('h3.sec-title'))));
    return sec;
  }

  /**
   * A choice of a layout for this kind of screen: Candela's, those the user keeps, the
   * one there is, and a copy of the screen's own. @param {{ label: string, layout: any, onChange: (layout: any) => void }} o
   */
  function layoutSelect({ label, layout, onChange }) {
    const mine = isObj(l.settings?.layout) ? l.settings.layout : null;
    const OWN = 'own', COPY = 'copy', KEPT = 'kept:', PRESET = 'preset:';
    let kept = [];
    const sel = selectInput({
      label, value: typeof layout === 'string' ? `${PRESET}${layout}` : OWN, settle: null,
      options: [
        ...(isObj(layout) ? [{ value: OWN, label: layoutName(layout.name || '') || t('customLayout') }] : []),
        ...ctx.presets().filter((p) => p.suits === l.suits).map((p) => ({ value: `${PRESET}${p.id}`, label: layoutName(p.name) })),
        ...(mine ? [{ value: COPY, label: t('copyOfMine', { name: layoutName(mine.name || '') || t('yourLayout') }) }] : []),
      ],
      onChange: (v) => {
        if (v === COPY) onChange(clone(mine));
        else if (v.startsWith(KEPT)) onChange(clone(kept[Number(v.slice(KEPT.length))].layout));
        else if (v !== OWN) onChange(v.slice(PRESET.length));
      },
    });
    keptLayouts(l.suits).then((list) => {
      kept = list;
      sel.append(...list.map((x, i) => h('option', { value: `${KEPT}${i}` }, layoutName(x.name))));
    }).catch(() => {});
    return sel;
  }

  /** Layouts shown one after the other with the screen's own, each as long. */
  function turnSection() {
    const every = num(l.settings?.turn?.every_s, 15);
    const layouts = Array.isArray(l.settings?.turn?.layouts) ? [...l.settings.turn.layouts] : [];
    const send = (seconds = every) => save({ turn: layouts.length ? { every_s: seconds, layouts } : null }, { redraw: true }).catch(() => {});
    const add = btn(t('turnAdd'), () => {
      const suiting = ctx.presets().filter((p) => p.suits === l.suits);
      const shown = [l.settings?.layout, ...layouts];
      const next = suiting.find((p) => !shown.includes(p.id)) || suiting[0];
      layouts.push(next ? next.id : clone(l.settings?.layout));
      send();
    }, { sm: true, icon: 'plus', disabled: layouts.length >= 8 });
    add.dataset.role = 'turn-add';
    const picture = btn(t('turnPicture'), () => choosePicture({
      onPick: (image, name) => {
        layouts.push({ name, background: { type: 'image', image, fit: 'cover' }, elements: [] });
        send();
      },
    }), { sm: true, icon: 'image', disabled: layouts.length >= 8 });
    picture.dataset.role = 'turn-picture';
    const rows = layouts.map((layout, i) => {
      const sel = layoutSelect({ label: t('turnLayout', { n: i + 1 }), layout, onChange: (v) => { layouts[i] = v; send(); } });
      sel.dataset.role = `turn-layout-${i}`;
      return h('div', { class: 'inline lcd-turn' }, sel, iconBtn('trash', t('turnRemove', { n: i + 1 }), () => { layouts.splice(i, 1); send(); }));
    });
    const seconds = numberInput({ value: every, min: 5, max: 3600, step: 1, int: true, label: t('turnSeconds'), onChange: (v) => send(v), width: '5.5rem' });
    seconds.dataset.role = 'turn-every';
    return h('section', { class: 'lcd-sec stack', dataset: { role: 'layout-turn' } },
      h('div', { class: 'inline' }, h('h3', { class: 'sec-title' }, t('turn')), infoTip(t('turnHelp'), t('turn'))),
      layouts.length ? h('div', { class: 'form' },
        ...formRow(t('turnLayouts'), h('div', { class: 'stack' }, ...rows)),
        ...formRow(t('turnEvery'), h('span', { class: 'inline' }, seconds, h('span', { class: 'unit' }, 's')))) : null,
      h('div', { class: 'inline' }, add, picture));
  }

  /**
   * Other layouts while games run: each rule names programs and a layout; the
   * first whose program runs shows, else the screen's own (programs named as the
   * on-screen display's groups name them).
   */
  function rulesSection() {
    const sec = h('section', { class: 'lcd-sec stack', dataset: { role: 'layout-rules' } }, h('h3', { class: 'sec-title' }, t('rules')));
    const rules = (Array.isArray(l.settings?.rules) ? l.settings.rules : []).map((r) => ({ programs: [...(r.programs || [])], layout: r.layout }));
    const sendRules = () => save({ rules: rules.filter((r) => r.programs.length && r.layout != null) }, { redraw: true }).catch(() => {});
    const presets = ctx.presets();
    const mine = isObj(l.settings?.layout) ? l.settings.layout : null;
    const layoutChoice = (r, i) => {
      const sel = layoutSelect({ label: t('ruleLayout', { n: i + 1 }), layout: r.layout, onChange: (v) => { r.layout = v; sendRules(); } });
      sel.dataset.role = `rule-layout-${i}`;
      return sel;
    };
    const list = h('div', { class: 'stack' });
    const draw = () => fill(list, rules.map((r, i) => {
      const choose = btn(r.programs.length ? t('changeGames') : t('chooseGames'), async () => {
        const next = await pickPrograms({ title: t('gamesForRule', { n: i + 1 }), intro: t('ruleIntro'), chosen: r.programs });
        if (next) { r.programs = next; sendRules(); }
      }, { sm: true, icon: 'games' });
      choose.dataset.role = `rule-games-${i}`;
      const remove = btn(t('removeRule'), () => { rules.splice(i, 1); sendRules(); }, { sm: true, ghost: true, icon: 'trash' });
      return h('div', { class: 'lcd-rule', dataset: { role: `rule-${i}` } },
        h('div', { class: 'form' },
          ...formRow(t('whileRuns'), h('div', { class: 'stack' }, programChips(r.programs, (p) => { r.programs = r.programs.filter((q) => q !== p); sendRules(); }, t('noGameYet')), h('div', {}, choose))),
          ...formRow(t('showsLayout'), layoutChoice(r, i))),
        h('div', { class: 'inline' }, remove));
    }));
    const addRule = btn(t('addRule'), async () => {
      const next = await pickPrograms({ title: t('gamesForRule', { n: rules.length + 1 }), intro: t('ruleIntro'), chosen: [] });
      if (!next?.length) return;
      const first = presets.find((p) => p.suits === l.suits);
      rules.push({ programs: next, layout: first ? first.id : clone(mine) });
      sendRules();
    }, { sm: true, icon: 'plus', disabled: rules.length >= 8 });
    addRule.dataset.role = 'rule-add';
    sec.append(h('p', { class: 'help' }, t('rulesHelp')), list, h('div', { class: 'inline' }, addRule));
    draw();
    // The games' names and icons come with the program list.
    loadPrograms().then(() => { if (rules.length && list.isConnected) draw(); }).catch(() => null);
    return sec;
  }

  /** Points an element at another signal, and suits its range and unit to it. */
  function useSignal(e, it) {
    e.value = it.value;
    const unit = it.unit ?? ctx.unitOf(it.value);
    const range = Array.isArray(it.range) ? it.range
      : unit === '°C' ? [25, 95] : unit === '%' ? [0, 100] : unit === 'RPM' ? [0, 3000] : null;
    if (range && e.type !== 'sparkline') { e.min = range[0]; e.max = range[1]; }
    if (e.type === 'value' && typeof unit === 'string' && unit) {
      e.unit = unit === '°C' && typeof e.unit === 'string' && e.unit.startsWith('°') ? e.unit : unit;
    }
  }

  function openEditor() {
    if (!editorDet) return;
    editorDet.open = true;
    editorDet.querySelector('textarea')?.focus();
  }

  function layoutEditor() {
    const body = h('div', { class: 'more-body stack' });
    const det = h('details', { class: 'more lcd-editor', open: lcdEditorsOpen.has(l.id) },
      h('summary', { dataset: { role: 'edit-layout' } }, icon('chev'), h('span', {}, t('editLayout')), lcdDrafts.has(l.id) ? h('span', { class: 'faint' }, t('unsavedChanges')) : null), body);
    editorDet = det;
    let built = false;
    const build = () => { if (!built) { built = true; buildEditor(body); } };
    det.addEventListener('toggle', () => {
      if (det.open) { lcdEditorsOpen.add(l.id); build(); } else lcdEditorsOpen.delete(l.id);
    });
    if (det.open) build();
    return h('section', { class: 'lcd-sec' }, det);
  }

  function buildEditor(body) {
    const cur = l.settings?.layout;
    // The user's own layout as the designer has it now (a change may still be on its way).
    const base = layoutEdit && !layoutEdit.preset ? layoutEdit.work : typeof cur === 'string' ? ctx.presets().find((p) => p.id === cur)?.layout : cur;
    let baseText = JSON.stringify(typeFirst(base ?? { elements: [] }), null, 2);
    const ta = h('textarea', { wrap: 'off', spellcheck: 'false', autocomplete: 'off', autocapitalize: 'off', 'aria-label': t('layoutJson', { name: who() }), dataset: { role: 'layout-json' } });
    ta.value = lcdDrafts.get(l.id) ?? baseText;
    const gutter = h('pre', { class: 'gutter', 'aria-hidden': 'true' });
    const status = h('div', { class: 'code-status', role: 'status' });
    const checkBox = h('div', { class: 'stack', 'aria-live': 'polite' });
    const bindings = h('div', { class: 'bindings', role: 'group', 'aria-label': t('bindingsLabel') });
    let parsed = null;
    let errLine = 0;
    const paintGutter = () => {
      const n = ta.value.split('\n').length;
      const key = `${n}:${errLine}`;
      if (gutter.dataset.key !== key) {
        gutter.dataset.key = key;
        const frag = document.createDocumentFragment();
        for (let i = 1; i <= n; i++) frag.append(i === errLine ? h('span', { class: 'err' }, `${i}\n`) : `${i}\n`);
        fill(gutter, frag);
      }
      gutter.scrollTop = ta.scrollTop;
    };
    function parse() {
      try {
        const v = JSON.parse(ta.value);
        if (!isObj(v)) throw new Error(t('notObject'));
        if (v.elements !== undefined && !Array.isArray(v.elements)) throw new Error(t('elementsList'));
        parsed = v;
        errLine = 0;
        status.className = 'code-status ok';
        fill(status, icon('check'), t('validJson', { n: (v.elements || []).length }));
      } catch (e) {
        parsed = null;
        const inf = jsonErrorText(e, ta.value);
        errLine = inf.line || 0;
        status.className = 'code-status bad';
        fill(status, icon('warn'), inf.text);
      }
      paintGutter();
    }
    const applyBtn = btn(t('apply'), () => apply(), { primary: true, sm: true });
    const revertBtn = btn(t('revert'), () => revert(), { sm: true, icon: 'undo', title: t('revertTitle') });
    const formatBtn = btn(t('format'), () => { if (parsed) { ta.value = JSON.stringify(parsed, null, 2); changed(false); } }, { sm: true, ghost: true });
    function sync() {
      const dirty = ta.value !== baseText;
      if (dirty) lcdDrafts.set(l.id, ta.value); else lcdDrafts.delete(l.id);
      // From the first letter on, the designer, the values and the pictures wait: Apply puts this text on the screen.
      layoutEdit?.hold(dirty);
      applyBtn.disabled = !parsed || !dirty;
      revertBtn.disabled = !dirty;
    }
    // Without a draft the text follows what the designer, the values and the pictures change.
    if (layoutEdit) {
      const edit = layoutEdit;
      let soon = 0;
      edit.views.set('json', () => {
        if (soon) return;
        soon = requestAnimationFrame(() => {
          soon = 0;
          if (edit !== layoutEdit || !ta.isConnected || ta.value !== baseText) return;
          const next = JSON.stringify(typeFirst(edit.work), null, 2);
          if (next === baseText) return;
          const top = ta.scrollTop;
          baseText = ta.value = next;
          ta.scrollTop = top;
          changed();
        });
      });
    }
    const check = debounce(async () => {
      if (!parsed) { fill(checkBox); return; }
      const sent = parsed;
      try {
        const r = await api.post('/api/lcd/layout/check', { layout: sent, lcd: l.id });
        if (sent !== parsed) return;
        const warnings = Array.isArray(r?.warnings) ? r.warnings : [];
        const missing = Array.isArray(r?.missing_signals) ? r.missing_signals : [];
        const noPictures = Array.isArray(r?.missing_pictures) ? r.missing_pictures : [];
        const unread = Array.isArray(r?.unreadable_pictures) ? r.unreadable_pictures.filter(isObj) : [];
        fill(checkBox,
          r?.ok === false ? note([h('strong', {}, t('notAccepted')), h('span', {}, r.error)], 'bad') : null,
          warnings.length ? note([h('strong', {}, t('mayNotLook')), h('ul', {}, warnings.map((w) => h('li', {}, w)))], 'warn') : null,
          missing.length ? h('p', { class: 'help' }, t('missingValues', { names: missing.join(', ') })) : null,
          noPictures.length ? note(t('missingPictures', { names: noPictures.join(', ') }), 'warn') : null,
          unread.length ? h('div', { title: unread.map((p) => `${p.name}: ${p.why}`).join('\n') },
            note(t('unreadablePictures', { names: unread.map((p) => p.name).join(', ') }), 'warn')) : null);
      } catch (e) { fill(checkBox, note(t('checkFailed', { why: e.message }), 'warn')); }
    }, 350);
    function changed(redrawBindings = true) {
      parse();
      if (redrawBindings && !bindings.contains(document.activeElement)) renderBindings();
      check();
      sync();
    }
    function writeBack() {
      const top = ta.scrollTop;
      ta.value = JSON.stringify(parsed, null, 2);
      ta.scrollTop = top;
      changed(false);
    }
    function renderBindings() {
      fill(bindings);
      const els = Array.isArray(parsed?.elements) ? parsed.elements : [];
      const rows = [];
      // Every edit writes the JSON back and parses it again, so a row edits element i of
      // the layout as it is now, never the object it was drawn from.
      const at = (i) => (isObj(parsed?.elements?.[i]) ? parsed.elements[i] : null);
      els.forEach((e, i) => {
        if (!isObj(e)) return;
        const what = `${i + 1}. ${humanize(e.type || 'element')}${e.label ? `, ${e.label}` : ''}`;
        if (typeof e.value === 'string' && ['ring', 'bar', 'value', 'sparkline'].includes(e.type)) {
          const input = h('input', { type: 'text', value: e.value, placeholder: t('signalPlaceholder'), 'aria-label': t('signalOf', { what }), dataset: { role: `binding-${i}` } });
          const use = (name) => { const cur = at(i); if (cur && name && name !== cur.value) { cur.value = name; writeBack(); } };
          const field = signalField(input, ctx.signalItems, { onPick: (it) => use(it.value) });
          input.addEventListener('change', () => use(input.value.trim()));
          rows.push(h('div', { class: 'binding' }, h('span', { class: 'binding-what' }, what), field.el));
        } else if (e.type === 'text' && typeof e.text === 'string') {
          const input = h('input', { type: 'text', value: e.text, 'aria-label': t('textOf', { what }), spellcheck: 'false', dataset: { role: `binding-${i}` } });
          const edited = () => { const cur = at(i); if (cur) { cur.text = input.value; writeBack(); } };
          input.addEventListener('input', edited);
          rows.push(h('div', { class: 'binding' }, h('span', { class: 'binding-what' }, what), input, signalInserter(input, edited)));
        }
      });
      if (rows.length) append(bindings, [h('p', { class: 'help' }, t('bindingsHelp')), rows]);
      else if (parsed) bindings.append(h('p', { class: 'help' }, t('noValues')));
    }
    async function apply() {
      if (!parsed) { ta.focus(); return; }
      await busy(applyBtn, async () => {
        try {
          const res = await patchLcd(l.id, { layout: parsed });
          lcdDrafts.delete(l.id);
          toast(t('applied'), { kind: 'ok', timeout: 1800 });
          if (isObj(res)) ctx.replace(res, true);
        } catch (e) {
          fill(checkBox, note([h('strong', {}, t('notApplied')), h('span', {}, e.message)], 'bad'));
        }
      }, t('applying'));
    }
    function revert() {
      ta.value = baseText;
      lcdDrafts.delete(l.id);
      changed();
      fill(checkBox);
      // Drawn while the draft was there: the designer comes back with the card.
      if (!layoutEdit) redrawLater();
    }
    ta.addEventListener('input', () => changed());
    ta.addEventListener('scroll', () => { gutter.scrollTop = ta.scrollTop; });
    ta.addEventListener('keydown', (e) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 's') { e.preventDefault(); apply(); }
    });
    append(body, [
      bindings,
      h('div', { class: 'code lcd-code' }, gutter, ta),
      status, checkBox,
      h('div', { class: 'inline' }, applyBtn, revertBtn, formatBtn, copyBtn(() => ta.value, t('copyJson'), t('copied'))),
      h('p', { class: 'help' }, t('elementsHelp')),
    ]);
    changed();
  }

  /** A combobox that inserts {signal} at the caret of `target`. */
  function signalInserter(target, onChange) {
    let caret = null;
    const remember = () => { caret = [target.selectionStart, target.selectionEnd]; };
    for (const ev of ['keyup', 'click', 'select', 'blur', 'input']) target.addEventListener(ev, remember);
    const pick = h('input', { type: 'text', class: 'insert', placeholder: t('insertValue'), 'aria-label': t('insertInto', { what: target.getAttribute('aria-label') || t('theText') }) });
    combobox(pick, ctx.textItems, {
      onPick: (it) => {
        const d = unitDecimals(it.unit || ctx.unitOf(it.value));
        const field = `{${it.value}${d ? `:${d}` : ''}}`;
        const v = target.value;
        const [a, b] = caret || [v.length, v.length];
        target.value = v.slice(0, a) + field + v.slice(b);
        caret = [a + field.length, a + field.length];
        pick.value = '';
        onChange();
        target.focus();
        target.setSelectionRange(caret[0], caret[1]);
      },
    });
    return pick;
  }

  function monitorSection() {
    const hw = caps.hw_monitor;
    const hs = l.settings?.hw_monitor || {};
    const layouts = Array.isArray(hw.layouts) ? hw.layouts : [];
    const layout = layouts.find((x) => x.id === hs.layout) || layouts[0];
    const themesFor = (lay) => (lay?.themes?.length ? lay.themes : hw.themes || []);
    const layoutSel = selectInput({
      label: t('hwLayout'), value: layout?.id,
      options: layouts.map((x) => ({ value: x.id, label: optionText(x.name) })),
      onChange: (id) => {
        const allowed = themesFor(layouts.find((x) => x.id === id));
        const body = { layout: id };
        if (!allowed.includes(hs.theme)) body.theme = allowed[0] ?? null;
        save({ hw_monitor: body }, { redraw: true }).catch(() => redrawLater());
      },
    });
    layoutSel.dataset.role = 'hw-layout';
    const themeSel = selectInput({
      label: t('theme'), value: hs.theme, options: themesFor(layout).map((th) => ({ value: th, label: t('themeN', { n: th }) })),
      onChange: (th) => save({ hw_monitor: { theme: Number(th) } }).catch(() => { themeSel.value = String(l.settings?.hw_monitor?.theme); }),
    });
    themeSel.dataset.role = 'hw-theme';
    append(form, [
      formRow(t('monitorLayout'), layoutSel),
      // A monitor with one theme has nothing to choose.
      (hw.themes || []).length > 1 ? formRow(t('theme'), themeSel, themesFor(layout).length === 1 ? t('oneTheme') : null) : null,
    ]);
    part(slotEditor(hw, hs, layout));
  }

  function slotEditor(hw, hs, layout) {
    const n = Math.max(1, num(layout?.slots, 1));
    const slots = (Array.isArray(hs.slots) ? hs.slots : []).map((x) => ({ label: String(x?.label ?? ''), value: String(x?.value ?? '') }));
    while (slots.length < n) slots.push({ label: '', value: '' });
    const send = debounce(() => save({ hw_monitor: { slots: slots.map((x) => ({ ...x })) } }).catch(() => {}), 600);
    const rows = h('div', { class: 'slots' });
    const updaters = [];
    for (let i = 0; i < n; i++) {
      const sl = slots[i];
      const lab = h('input', { type: 'text', value: sl.label, placeholder: t('label'), spellcheck: 'false', autocomplete: 'off', 'aria-label': t('slotLabel', { n: i + 1 }), dataset: { role: `slot-label-${i}` } });
      const val = h('input', { type: 'text', value: sl.value, placeholder: t('valuePlaceholder'), spellcheck: 'false', autocomplete: 'off', 'aria-label': t('slotValue', { n: i + 1 }), dataset: { role: `slot-value-${i}` } });
      const now = h('div', { class: 'slot-now', 'aria-live': 'off' });
      const edited = () => { sl.label = lab.value; sl.value = val.value; update(); send(); };
      lab.addEventListener('input', edited);
      val.addEventListener('input', edited);
      const update = () => {
        const values = ctx.values();
        const L = fillTemplate(sl.label, values), V = fillTemplate(sl.value, values);
        const lCut = cutBytes(L, num(hw.label_max_bytes, 64)), vCut = cutBytes(V, num(hw.value_max_bytes, 64));
        fill(now, h('span', { class: 'slot-out' }, h('span', {}, lCut || ' '), h('b', {}, vCut || ' ')),
          lCut !== L || vCut !== V ? h('span', { class: 'warn-text' }, lCut !== L ? t('tooLongLabels', { max: hw.label_max_bytes }) : t('tooLongValues', { max: hw.value_max_bytes })) : null);
      };
      updaters.push(update);
      update();
      rows.append(h('div', { class: 'slot' },
        h('span', { class: 'slot-no', 'aria-hidden': 'true' }, String(i + 1)),
        h('div', { class: 'slot-fields' }, lab, val, signalInserter(val, edited)),
        now));
    }
    const live = () => updaters.forEach((u) => u());
    cardLive.add(live);
    ctx.live.add(live);
    const reset = btn(t('useDefaults'), () => save({ hw_monitor: { slots: null } }, { redraw: true }).catch(() => {}), { sm: true, icon: 'reset' });
    return h('section', { class: 'lcd-sec stack' },
      h('div', { class: 'row-between' }, h('h3', { class: 'sec-title' }, t('panelValues', { n })), reset),
      rows,
      h('p', { class: 'help' }, t('slotsHelp', { label: hw.label_max_bytes, value: hw.value_max_bytes })));
  }

  /* The screen's own driver options (the device's are in its Settings › Driver options) */
  if (Array.isArray(l.options) && l.options.length) {
    part(h('section', { class: 'lcd-sec' }, h('h3', { class: 'sec-title' }, t('options')),
      h('div', { class: 'opt-list' }, optionRows(l, l.options, null, patchLcd))));
  }

  /* Flash memory (the ASUS panel): clearly apart, and only on confirmation */
  if (caps.flash_images) {
    const f = caps.flash_images;
    const ready = l.enabled && l.status?.state === 'running';
    flashNote = h('div', { class: 'stack', dataset: { role: 'unsure-slots' } });
    part(h('section', { class: 'lcd-sec flash-sec' },
      h('div', { class: 'row-between' }, h('h3', { class: 'sec-title' }, icon('warn'), t('flash')), badge(t('slots', { n: f.slots }), 'line')),
      h('p', { class: 'help' }, t('flashHelp', { n: f.slots, w: f.width, h: f.height })),
      flashNote,
      h('div', { class: 'inline' },
        btn(t('uploadFlash'), () => lcdFlashUpload(l, ctx, who()), { icon: 'upload', disabled: !ready, title: ready ? null : t('mustRun') }),
        btn(t('eraseSlotMenu'), () => lcdFlashErase(l, ctx, who()), { icon: 'trash', ghost: true, disabled: !ready }))));
  }

  /* Panel firmware (the X870E Extreme's panel only, never the Glacial's) */
  if (l.firmware_update) part(panelFirmwareSection({ lcd: l.id, mode: 'normal' }, who(), !!caps.live));
  else if (isGlacialPanel(l)) {
    part(h('section', { class: 'lcd-sec' },
      h('h3', { class: 'sec-title' }, t('panelFirmware')),
      h('p', { class: 'help', dataset: { role: 'glacial-firmware' } }, ...withLink(t('glacialText'), extLink(GLACIAL_ISSUE, t('glacialLink'))))));
  }

  if (l.experimental) main.append(note(t('experimentalNote'), 'warn'));

  updateStatus();
  return card;
}

/** "Upload wallpaper to flash": crop and scale in the browser, confirm, then write. `name`: what the card calls the screen. */
function lcdFlashUpload(l, ctx, name = l.name) {
  const f = l.capabilities?.flash_images;
  if (!f) return;
  const W = f.width, H = f.height;
  const scale = Math.min(216 / W, 384 / H);
  const dw = Math.round(W * scale), dh = Math.round(H * scale);
  const dpr = Math.min(2, window.devicePixelRatio || 1);
  const view = h('canvas', { class: 'crop', width: Math.round(dw * dpr), height: Math.round(dh * dpr), style: { width: `${dw}px`, height: `${dh}px` }, 'aria-label': t('cropAria') });
  const vctx = view.getContext('2d');
  let image = null;
  let zoom = 1, ox = 0, oy = 0, fit = 'cover';
  const file = h('input', { type: 'file', accept: 'image/*', class: 'vh', 'aria-label': t('choosePictureAria') });
  const fileBtn = btn(t('choosePicture'), () => file.click(), { icon: 'image' });
  const fileName = h('span', { class: 'help' }, t('fileTypes'));
  const z = fader({ value: 1, min: 1, max: 4, step: 0.01, percent: true, label: t('zoom'), onInput: (v) => { zoom = v; draw(); } });
  const fitCtl = segmented({ label: t('fit'), value: fit, options: [{ value: 'cover', label: t('fitCover') }, { value: 'contain', label: t('fitContain') }], onChange: (v) => { fit = v; ox = 0; oy = 0; draw(); } });
  const slotSel = selectInput({ label: t('flashSlot'), value: num(l.settings?.flash_slot), options: Array.from({ length: f.slots }, (_, i) => ({ value: i, label: t('slotN', { n: i + 1 }) })), onChange: () => syncConfirm() });
  const agree = h('input', { type: 'checkbox' });
  const agreeText = h('span', {});
  const err = h('div', { 'aria-live': 'polite' });

  /** Places the picture on a W×H frame: [x, y, w, h] in panel pixels. */
  function placement() {
    const s = (fit === 'cover' ? Math.max(W / image.width, H / image.height) : Math.min(W / image.width, H / image.height)) * zoom;
    const w = image.width * s, hh = image.height * s;
    // Keep the frame covered when filling; anything goes for the whole picture.
    const mx = Math.max(0, (w - W) / 2), my = Math.max(0, (hh - H) / 2);
    if (fit === 'cover') { ox = clamp(ox, -mx, mx); oy = clamp(oy, -my, my); }
    return [(W - w) / 2 + ox, (H - hh) / 2 + oy, w, hh];
  }
  function paint(c2d, k) {
    c2d.fillStyle = '#000';
    c2d.fillRect(0, 0, W * k, H * k);
    if (!image) return;
    const [x, y, w, hh] = placement();
    c2d.imageSmoothingQuality = 'high';
    c2d.drawImage(image, x * k, y * k, w * k, hh * k);
  }
  function draw() {
    paint(vctx, scale * dpr);
    if (!image) {
      vctx.fillStyle = '#8a9099';
      vctx.font = `${13 * dpr}px system-ui, sans-serif`;
      vctx.textAlign = 'center';
      vctx.fillText(t('noPicture'), view.width / 2, view.height / 2);
    }
  }
  function syncConfirm() {
    agreeText.textContent = t('agreeFlash', { n: Number(slotSel.value) + 1 });
    write.disabled = !image || !agree.checked;
  }
  file.addEventListener('change', () => {
    const fl = file.files?.[0];
    if (!fl) return;
    const url = URL.createObjectURL(fl);
    const im = new Image();
    im.onload = () => { image = im; zoom = 1; ox = 0; oy = 0; z.set(1); fileName.textContent = fl.name; draw(); syncConfirm(); URL.revokeObjectURL(url); };
    im.onerror = () => { fill(err, note(t('notPicture'), 'bad')); URL.revokeObjectURL(url); };
    im.src = url;
  });
  view.addEventListener('pointerdown', (e) => {
    if (!image) return;
    e.preventDefault();
    view.setPointerCapture(e.pointerId);
    const start = [e.clientX, e.clientY, ox, oy];
    const move = (ev) => { ox = start[2] + (ev.clientX - start[0]) / scale; oy = start[3] + (ev.clientY - start[1]) / scale; draw(); };
    const up = () => { view.removeEventListener('pointermove', move); view.removeEventListener('pointerup', up); };
    view.addEventListener('pointermove', move);
    view.addEventListener('pointerup', up);
  });
  view.addEventListener('wheel', (e) => {
    if (!image) return;
    e.preventDefault();
    zoom = clamp(zoom * (e.deltaY < 0 ? 1.08 : 1 / 1.08), 1, 4);
    z.set(zoom);
    draw();
  }, { passive: false });
  agree.addEventListener('change', syncConfirm);

  const cancel = btn(t('cancel'), () => dlg.close());
  const write = btn(t('writeFlash'), () => doWrite(), { primary: true, danger: true, disabled: true });
  async function doWrite() {
    if (!image || !agree.checked) return;
    const slot = Number(slotSel.value);
    const out = h('canvas', { width: W, height: H });
    const o = out.getContext('2d');
    paint(o, 1);
    const rgba = bytesToBase64(o.getImageData(0, 0, W, H).data);
    fill(err);
    await busy(write, async () => {
      try {
        const res = await api.post(`${lcdUrl(l.id)}/flash/${slot}`, { confirm: true, width: W, height: H, rgba }, { timeout: LONG_TIMEOUT });
        dlg.close();
        toast(t('written', { n: slot + 1, name }), { kind: 'ok' });
        if (isObj(res)) ctx.replace(res, true);
      } catch (e) {
        fill(err, note([h('strong', {}, t('notWritten')), h('span', {}, e.message)], 'bad'));
      }
    }, t('writing'));
  }

  const body = h('div', { class: 'flash-dlg' },
    note([h('strong', {}, t('flashWarn')),
      h('span', {}, t('flashWarnText'))], 'warn'),
    h('div', { class: 'flash-grid' },
      h('div', { class: 'crop-wrap' }, view),
      h('cd-form', {},
        kitRow(t('picture'), h('div', { class: 'imp-line' }, fileBtn, file, fileName), t('dragHelp', { w: W, h: H })),
        kitRow(t('zoom'), z.el),
        kitRow(t('fit'), fitCtl),
        kitRow(t('slot'), slotSel))),
    h('label', { class: 'agree' }, agree, agreeText),
    err);
  fileBtn.autofocus = true;
  const dlg = openDialog({ heading: t('uploadTitle', { name }), body, footer: [cancel, write], wide: true });
  syncConfirm();
  draw();
}

/** Erases one flash slot, after confirmation. `name`: what the card calls the screen. */
function lcdFlashErase(l, ctx, name = l.name) {
  const f = l.capabilities?.flash_images;
  if (!f) return;
  const slotSel = selectInput({ label: t('flashSlot'), value: num(l.settings?.flash_slot), options: Array.from({ length: f.slots }, (_, i) => ({ value: i, label: t('slotN', { n: i + 1 }) })), onChange: () => {} });
  const err = h('div', { 'aria-live': 'polite' });
  const cancel = btn(t('cancel'), () => dlg.close());
  const erase = btn(t('eraseSlot'), async () => {
    const slot = Number(slotSel.value);
    await busy(erase, async () => {
      try {
        const res = await api.post(`${lcdUrl(l.id)}/flash/${slot}/erase`, { confirm: true }, { timeout: LONG_TIMEOUT });
        dlg.close();
        toast(t('erased', { n: slot + 1 }), { kind: 'ok' });
        if (isObj(res)) ctx.replace(res, true);
      } catch (e) { fill(err, note([h('strong', {}, t('notErased')), h('span', {}, e.message)], 'bad')); }
    }, t('erasing'));
  }, { primary: true, danger: true });
  cancel.autofocus = true;
  const dlg = openDialog({
    heading: t('eraseTitle', { name }),
    body: h('div', { class: 'stack' },
      h('p', { class: 'dlg-text' }, t('eraseText')),
      h('cd-form', {}, kitRow(t('slotToErase'), slotSel)), err),
    footer: [cancel, erase],
  });
}

/* ═════════════ Panel firmware (the X870E Extreme's panel) ═════════════ */

const FIRMWARE_URL = '/api/lcd/firmware';
const DOWNLOADS_URL = '/api/lcd/firmware/downloads';
const PATCHER_URL = 'https://github.com/FireRat666/X870E-LCD-Tool';
const ASUS_FIRMWARE_URL = 'https://rog.asus.com/motherboards/rog-crosshair/rog-crosshair-x870e-extreme/helpdesk_bios/';
const FIRMWARE_STAGES = ['starting', 'entering_update_mode', 'waiting_for_update_mode', 'connecting', 'reading_info', 'erasing', 'announcing', 'writing', 'restarting', 'waiting_for_panel', 'done'];
const extLink = (href, text) => h('a', { href, target: '_blank', rel: 'noopener noreferrer' }, text);
/** The two things the section installs: the file the daemon must recognise, and the words. */
const FIRMWARE_KINDS = () => ({
  patched: {
    want: 'patched_0109',
    action: t('patched.action'),
    title: (name) => t('patched.title', { name }),
    help: () => withLink(t('patched.help'), extLink(PATCHER_URL, 'X870E-LCD-Tool')),
    wrong: t('patched.wrong'),
  },
  stock: {
    want: 'stock_0109',
    action: t('stock.action'),
    title: (name) => t('stock.title', { name }),
    help: () => withLink(t('stock.help'), extLink(ASUS_FIRMWARE_URL, t('stock.link'))),
    wrong: t('stock.wrong'),
  },
});

/**
 * The "Panel firmware" section of the Extreme panel's card. `target`: { lcd, mode }.
 * `live`: Candela's record says the panel runs the streaming firmware it installed,
 * so the Dashboard mode is offered (the panel itself can't tell).
 */
function panelFirmwareSection(target, name, live) {
  const here = onThisPc();
  return h('section', { class: 'lcd-sec flash-sec' },
    h('div', { class: 'row-between' }, h('h3', { class: 'sec-title' }, icon('warn'), t('panelFirmware')), badge(live ? t('streaming') : t('experimental'), 'line')),
    h('p', { class: 'help' }, t('firmwareHelp')),
    h('p', { class: 'help' }, live
      ? t('firmwareLive')
      : t('firmwareNotLive')),
    h('div', { class: 'inline' },
      btn(FIRMWARE_KINDS().patched.action, () => panelFirmwareDialog(target, 'patched', name), { icon: 'upload', disabled: !here, title: here ? null : t('onlyHere') }),
      btn(FIRMWARE_KINDS().stock.action, () => panelFirmwareDialog(target, 'stock', name), { icon: 'reset', ghost: true, disabled: !here })));
}

/** How far an update is, as a <cd-progress>. */
function firmwareProgress(job) {
  const bar = document.createElement('cd-progress');
  const total = num(job?.chunks_total, 2047);
  bar.label = FIRMWARE_STAGES.includes(job?.stage) ? t(`stage.${job.stage}`) : t('working');
  bar.value = job?.stage === 'writing' || job?.stage === 'done' ? num(job.chunks_done) : null;
  bar.max = total;
  bar.detail = t('partsWritten', { done: num(job?.chunks_done), total });
  if (job?.state === 'done') bar.tone = 'ok';
  else if (job?.state === 'failed') bar.tone = 'bad';
  return bar;
}

/**
 * Above the Devices page's list: an X870E Extreme panel in update mode (an earlier
 * update failed, so it has no screen of its own), or an update running.
 * @param {AbortSignal} signal
 */
export function panelFirmwareNotice(signal) {
  const box = h('div', { hidden: true });
  let timer = 0;
  async function load() {
    let v;
    try { v = await apiMaybe(FIRMWARE_URL); } catch { v = null; }
    if (signal.aborted) return;
    const panels = Array.isArray(v?.panels) ? v.panels : [];
    const stuck = panels.find((p) => p?.mode === 'update');
    const job = isObj(v?.job) ? v.job : null;
    const running = job?.state === 'running';
    if (running) {
      fill(box, note([h('strong', {}, `${t('updatingFirmware')} `), h('span', {}, t('dontShutDown')), firmwareProgress(job)], 'warn'));
    } else if (stuck) {
      const target = { lcd: null, mode: 'update' };
      const name = t('stuckName');
      fill(box, note([
        h('strong', {}, `${t('stuck')} `),
        h('span', {}, t('stuckText')),
        onThisPc() ? h('div', { class: 'inline' },
          btn(FIRMWARE_KINDS().stock.action, () => panelFirmwareDialog(target, 'stock', name, load), { sm: true, primary: true }),
          btn(FIRMWARE_KINDS().patched.action, () => panelFirmwareDialog(target, 'patched', name, load), { sm: true, ghost: true })) : null,
      ], 'warn'));
    }
    box.hidden = !running && !stuck;
    clearTimeout(timer);
    if (running) timer = window.setTimeout(load, 2000);
  }
  signal.addEventListener('abort', () => clearTimeout(timer));
  load();
  return box;
}

/**
 * A download for the firmware dialogs: its button, what it contacts, then
 * progress and the saved file (version, where, the checksum's result, Open
 * folder) or why it failed. Nothing goes out before the button is pressed.
 * `onDone(job)`: after a download that worked.
 * @param {'asus_0109' | 'tool'} what
 * @param {{ label: string, closed: () => boolean, onDone?: (job: any) => void, beside?: Node }} opts
 */
function firmwareDownload(what, opts) {
  const here = onThisPc();
  const contacts = h('p', { class: 'help', dataset: { role: 'contacts' } });
  let started = false;
  const status = h('div', { class: 'fw-dl-status', 'aria-live': 'polite', dataset: { role: 'download-status' } });
  apiMaybe(DOWNLOADS_URL).then((v) => {
    contacts.textContent = contactsText(v?.sources?.[what]?.contacts);
    // The last download since the service started: one that still runs (the
    // dialog was closed meanwhile) is followed, one that worked is shown.
    const job = v?.jobs?.[what];
    if (opts.closed() || started) return;
    if (job?.state === 'running' || job?.state === 'done') follow(job);
  }).catch(() => {});
  const button = btn(opts.label, start, {
    icon: 'download', disabled: !here, title: here ? null : t('onlyHere'),
  });
  button.dataset.role = `download-${what}`;

  function show(job) {
    if (job?.state === 'running') {
      const bar = document.createElement('cd-progress');
      Object.assign(bar, progressOf(job));
      fill(status, bar);
    } else if (job?.state === 'done') {
      const open = here ? btn(t('openFolder'), async () => {
        try { await api.post(`${DOWNLOADS_URL}/open`, {}); } catch (e) { toast(e.message, { kind: 'bad' }); }
      }, { sm: true, icon: 'folder' }) : null;
      const version = what === 'tool' ? versionText(job) : '';
      fill(status, note([
        h('strong', {}, version ? t('downloadedVersion', { name: job.name, version }) : t('downloaded', { name: job.name })),
        h('dl', { class: 'fw-dl-facts' },
          h('dt', {}, t('savedAs')), h('dd', {}, h('code', {}, String(job.path || ''))),
          h('dt', {}, t('checksum')), h('dd', {}, String(job.checked || '')),
          h('dt', {}, 'SHA-256'), h('dd', {}, h('code', { class: 'fw-dl-hash' }, String(job.sha256 || '')))),
        open ? h('div', { class: 'inline' }, open) : null,
      ], 'ok'));
    } else if (job?.state === 'failed') {
      const page = what === 'tool' ? extLink(job.release || TOOL_RELEASES, t('openReleases'))
        : extLink(ASUS_FIRMWARE_URL, t('openAsus'));
      fill(status, note([
        h('strong', {}, problemTitle(job.problem)),
        h('span', {}, String(job.error || '')),
        h('span', {}, page),
      ], job.problem === 'no_asset' ? 'warn' : 'bad'));
    } else fill(status);
  }

  async function follow(job) {
    const id = job?.id;
    show(job);
    while (job?.state === 'running' && !opts.closed()) {
      await new Promise((r) => window.setTimeout(r, 500));
      let next;
      try { next = (await api.get(DOWNLOADS_URL))?.jobs?.[what]; } catch { next = null; }
      if (opts.closed()) return;
      if (isObj(next) && next.id === id) { job = next; show(job); }
    }
    if (job?.state === 'done') opts.onDone?.(job);
  }

  async function start() {
    started = true;
    fill(status);
    await busy(button, async () => {
      let job;
      try { job = await api.post(DOWNLOADS_URL, { what }); } catch (e) {
        fill(status, note([h('strong', {}, `${t('notStarted')} `), h('span', {}, e.message)], 'bad'));
        return;
      }
      await follow(job);
    }, t('downloading'));
  }

  return {
    button,
    el: h('div', { class: 'fw-dl', dataset: { download: what } },
      h('div', { class: 'inline' }, button, opts.beside || null), contacts, status),
  };
}

/**
 * Installs a firmware file on the panel: pick it, the service says what it is,
 * the user confirms the warning (and, for the patched file, that it is
 * third-party code), then progress and the result. `kind`: 'patched' or 'stock'.
 */
function panelFirmwareDialog(target, kind, name, onFinished) {
  const K = FIRMWARE_KINDS()[kind];
  let data = null;
  /** The file Candela downloaded (Restore: ASUS's 0109) or made (the streaming
   * firmware, with the bundled patcher), instead of a picked file. */
  let downloaded = false;
  let running = false;
  let closed = false;
  const file = h('input', { type: 'file', accept: '.bin,application/octet-stream', class: 'vh', 'aria-label': t('chooseFirmwareAria') });
  const fileBtn = btn(t('chooseFirmware'), () => file.click(), { icon: 'upload' });
  const fileInfo = h('div', { 'aria-live': 'polite' }, h('p', { class: 'help' }, t('noFile')));
  const agree = h('input', { type: 'checkbox' });
  const custom = h('input', { type: 'checkbox' });
  const out = h('div', { class: 'stack', 'aria-live': 'polite' });
  /** The one-step button (Windows, with the bundled patcher), once it is shown. @type {HTMLButtonElement | null} */
  let autoBtn = null;
  const sync = () => {
    install.disabled = running || !(data || downloaded) || !agree.checked || (kind === 'patched' && !custom.checked);
    // Making the file writes nothing to the panel: no confirmation needed for it.
    if (autoBtn) autoBtn.disabled = running;
  };
  agree.addEventListener('change', sync);
  custom.addEventListener('change', sync);

  file.addEventListener('change', async () => {
    const f = file.files?.[0];
    data = null;
    downloaded = false;
    sync();
    if (!f) return;
    fill(fileInfo, h('p', { class: 'help' }, t('checking', { name: f.name })));
    try {
      const b64 = bytesToBase64(new Uint8Array(await f.arrayBuffer()));
      const r = await api.post(`${FIRMWARE_URL}/check`, { data: b64 }, { timeout: LONG_TIMEOUT });
      if (!r?.ok) fill(fileInfo, note([h('strong', {}, `${t('cantInstall', { name: f.name })} `), h('span', {}, String(r?.reason || t('notRecognised')))], 'bad'));
      else if (r.kind !== K.want) fill(fileInfo, note([h('strong', {}, `${f.name}: `), h('span', {}, K.wrong)], 'bad'));
      else {
        data = b64;
        fill(fileInfo, note([h('strong', {}, `${t('described', { name: f.name, description: r.description })} `), h('span', {}, t('checkedOk'))], 'ok'));
      }
    } catch (e) {
      fill(fileInfo, note([h('strong', {}, `${t('notChecked')} `), h('span', {}, e.message)], 'bad'));
    }
    sync();
  });

  async function follow() {
    while (!closed) {
      let job;
      try { job = (await api.get(FIRMWARE_URL))?.job; } catch { job = null; }
      if (closed) return;
      if (isObj(job)) {
        if (job.state === 'running') fill(out, firmwareProgress(job));
        else { done(job); return; }
      }
      await new Promise((r) => window.setTimeout(r, 1000));
    }
  }

  function done(job) {
    running = false;
    cancel.disabled = false;
    if (job.state === 'done') {
      fill(out, firmwareProgress(job), note([
        h('strong', {}, `${t(kind === 'patched' ? 'patchedInstalled' : 'stockInstalled')} `),
        h('span', {}, job.next || t('restarted')),
        h('span', {}, ` ${t('uploadAgain')}`),
      ], 'ok'));
      toast(t(kind === 'patched' ? 'patchedToast' : 'stockToast'), { kind: 'ok' });
    } else {
      const again = btn(FIRMWARE_KINDS().stock.action, () => { dlg.close(); panelFirmwareDialog({ lcd: null, mode: 'update' }, 'stock', name, onFinished); }, { sm: true, primary: true });
      fill(out, firmwareProgress(job), note([
        h('strong', {}, `${t('updateStopped')} `),
        h('span', {}, String(job.error || '')),
        h('p', {}, String(job.next || '')),
        job.erased ? h('div', {}, again) : null,
      ], 'bad'));
    }
    sync();
    onFinished?.();
  }

  const cancel = btn(t('close'), () => dlg.close());
  const install = btn(t(kind === 'patched' ? 'installPatched' : 'installStock'), async () => {
    if (!(data || downloaded) || !agree.checked) return;
    fill(out);
    running = true;
    sync();
    await busy(install, async () => {
      try {
        const file = downloaded ? { downloaded: kind === 'patched' ? 'patched_0109' : 'asus_0109' } : { data };
        await api.post(`${FIRMWARE_URL}/flash`, { confirm: true, custom_firmware: kind === 'patched' && custom.checked, ...file, lcd: target.lcd }, { timeout: LONG_TIMEOUT });
        cancel.disabled = true;
        await follow();
      } catch (e) {
        running = false;
        fill(out, note([h('strong', {}, `${t('notStarted')} `), h('span', {}, e.message)], 'bad'));
      }
    }, t('updating'));
    sync();
  }, { primary: true, danger: true, disabled: true });

  const warning = note([
    h('strong', {}, t('warnTitle')),
    h('ul', {},
      h('li', {}, t('warnPanelOnly')),
      h('li', {}, t('warnUnplug')),
      h('li', {}, t('warnFails')),
      h('li', {}, t('warnThirdParty')),
      h('li', {}, t('warnWarranty')),
      h('li', {}, t('warnWallpapers')),
      h('li', {}, t('warnArmoury')),
      h('li', {}, t('warnGlacial'))),
  ], 'warn');

  const isClosed = () => closed;
  /** Where the file comes from: Restore downloads it or takes the picked file; the
   * streaming firmware is made in steps, then picked. */
  let source;
  if (kind === 'stock') {
    const asus = firmwareDownload('asus_0109', {
      label: t('downloadAsus'), closed: isClosed, beside: h('span', { class: 'inline' }, h('span', { class: 'help' }, t('or')), fileBtn, file),
      onDone: () => {
        data = null;
        downloaded = true;
        file.value = '';
        fill(fileInfo, h('p', { class: 'help', dataset: { role: 'source' } }, t('restoreUses')));
        sync();
      },
    });
    source = [h('p', { class: 'help' }, K.help()), asus.el];
  } else {
    const stepsId = uid('fw-steps');
    const asus = firmwareDownload('asus_0109', { label: t('downloadAsus'), closed: isClosed });
    const tool = firmwareDownload('tool', {
      label: t('downloadTool'), closed: isClosed,
      beside: extLink(TOOL_RELEASES, t('releases')),
    });
    // On Windows with the patcher that comes with Candela: everything in one go.
    const auto = h('div', { hidden: true, dataset: { role: 'auto-patch' } });
    const manual = h('div', { class: 'stack' });
    apiMaybe(DOWNLOADS_URL).then((v) => {
      if (closed) return;
      if (v?.patcher?.bundled) {
        autoBtn = btn(t('autoButton'), runAuto, { icon: 'download' });
        autoBtn.dataset.role = 'auto-patch-button';
        fill(auto, autoSection(autoBtn));
        auto.hidden = false;
        // The steps by hand are for systems without it; a file made elsewhere can still be picked.
        fill(manual, h('p', {}, t('orPick')), h('div', { class: 'inline' }, fileBtn, file));
        sync();
      } else if (v?.platform?.os === 'windows') {
        manual.prepend(note(h('span', {}, t('noPatcher')), 'warn'));
      }
    }).catch(() => {});
    source = [
      h('p', { class: 'help' }, K.help()),
      auto,
      manual,
    ];
    append(manual, [
      h('section', { class: 'fw-steps', 'aria-labelledby': stepsId },
        h('h3', { class: 'sec-title', id: stepsId }, t('makeStreaming')),
        h('ol', {},
          h('li', {}, h('p', {}, h('strong', {}, `${t('step1')} `), t('step1Text')), asus.el),
          h('li', {}, h('p', {}, h('strong', {}, `${t('step2Patcher')} `), t('step2PatcherText')), tool.el),
          h('li', {}, h('p', {}, h('strong', {}, `${t('step3')} `), t('step3Text'))),
          h('li', {}, h('p', {}, h('strong', {}, `${t('step4')} `), t('step4Text')), h('div', { class: 'inline' }, fileBtn, file)))),
    ]);
  }

  /** The one-step way's three steps, each with its state. Installing is the dialog's own button. */
  const AUTO_STEPS = ['download', 'patch', 'check'];
  const autoItems = AUTO_STEPS.map((step) => h('li', { dataset: { step, state: 'waiting' } },
    h('span', {}, t(`auto.${step}`)), ' ', h('span', { class: 'fw-step-state' }, t('auto.waiting'))));
  const autoStatus = h('div', { class: 'fw-dl-status', 'aria-live': 'polite', dataset: { role: 'auto-status' } });
  /** Sets the state of the steps: those before `n` done, `n` in `state`, the rest waiting. */
  function autoStep(n, state) {
    autoItems.forEach((li, i) => {
      const st = i < n ? 'done' : i === n ? state : 'waiting';
      li.dataset.state = st;
      fill(/** @type {HTMLElement} */ (li.lastChild), t(`auto.${st}`));
    });
  }

  /** The credit (in the dialog's normal text), the button and its steps. @param {HTMLButtonElement} button */
  function autoSection(button) {
    const id = uid('fw-auto');
    return h('section', { class: 'fw-steps fw-auto', 'aria-labelledby': id },
      h('h3', { class: 'sec-title', id }, t('autoTitle')),
      h('div', { class: 'inline' }, button),
      h('p', { class: 'fw-credit', dataset: { role: 'credit' } }, ...withLink(t('credit'), extLink(PATCHER_URL, 'X870E-LCD-Tool'))),
      h('p', { class: 'help' }, t('autoHint')),
      h('ol', { class: 'fw-auto-steps' }, ...autoItems),
      autoStatus);
  }

  /** Download (or reuse) ASUS's 0109, patch, check (the service). Writes nothing to
   * the panel: the Install button does that, after both confirmations. */
  async function runAuto() {
    if (running) return;
    running = true;
    sync();
    fill(out);
    autoStep(0, 'running');
    const stepOf = (/** @type {any} */ job) => (job?.stage === 'patching' ? 1 : job?.stage === 'verifying' ? 2 : job?.stage === 'done' ? 3 : 0);
    const stop = (/** @type {number} */ n, /** @type {Node[]} */ words) => {
      autoStep(n, 'failed');
      fill(autoStatus, note([h('strong', {}, `${t('autoStopped')} `), ...words], 'bad'));
      running = false;
      sync();
    };
    let job;
    try { job = await api.post(DOWNLOADS_URL, { what: 'patched_0109' }); } catch (e) {
      stop(0, [h('span', {}, e.message)]);
      return;
    }
    const id = job?.id;
    while (job?.state === 'running' && !closed) {
      autoStep(stepOf(job), 'running');
      const bar = document.createElement('cd-progress');
      Object.assign(bar, progressOf(job));
      fill(autoStatus, bar);
      await new Promise((r) => window.setTimeout(r, 500));
      let next;
      try { next = (await api.get(DOWNLOADS_URL))?.jobs?.patched_0109; } catch { next = null; }
      if (isObj(next) && next.id === id) job = next;
    }
    if (closed) return;
    if (job?.state !== 'done') {
      stop(stepOf(job), [h('strong', {}, `${problemTitle(job?.problem)} `), h('span', {}, String(job?.error || ''))]);
      return;
    }
    autoStep(3, 'done');
    running = false;
    data = null;
    downloaded = true;
    file.value = '';
    fill(autoStatus, note([h('span', {}, t('autoChecked', { sha: String(job.sha256 || '') })), h('strong', {}, ` ${t('autoReady')}`)], 'ok'));
    fill(fileInfo);
    sync();
  }

  const body = h('div', { class: 'flash-dlg' },
    warning,
    ...source,
    fileInfo,
    h('label', { class: 'agree' }, agree, h('span', {}, t('agreeRewrite'))),
    kind === 'patched' ? h('label', { class: 'agree' }, custom, h('span', {}, t('agreeThirdParty'))) : null,
    out);
  // The way out has the focus: the warning stays in view, and the rest still loads.
  cancel.autofocus = true;
  const dlg = openDialog({
    heading: K.title(name),
    body,
    footer: [cancel, install],
    wide: true,
    tall: true,
    onClose: () => { closed = true; if (running) toast(t('keepsRunning'), { kind: 'info' }); },
  });
}
