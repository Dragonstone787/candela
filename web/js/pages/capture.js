// Device capture page (the Device capture module): records what a maker's app
// sends to a device, one labelled step at a time, and lists which bytes each step
// changed; exports for Wireshark and for an issue report. The navigation shows it
// while the module is on (shell.js). While a capture runs, its counters
// are read once a second, only while this page is open. What Candela handed back
// for a capture is taken back when it ends, however it ends, unless "Take it back
// after the capture" is unticked (the service keeps that choice).

import { pageHref } from '../lib/route.js';
import { enc, isObj, num } from '../lib/util.js';
import { fmtNum, listText } from '../lib/format.js';
import { handBackPlan, membersOf } from '../lib/devices.js';
import {
  devicesText, droppedText, etwText, exportName, exportUrl, fmtBytes, fmtCount, fmtDuration, fmtWhen, noneWithData,
  platformName, sniffCapture, sourceText, usbIds,
} from '../lib/capture.js';
import {
  api, apiMaybe, btn, busy, fill, h, icon, iconBtn, LONG_TIMEOUT, on, PAGES, reportError, toast,
} from '../core.js';
import { html } from '../base/lit.js';
import { openDialog } from '../kit/dialog.js';
import { pickRow } from '../kit/list.js';
import {
  badge, confirmDialog, copyBtn, emptyState, infoTip, kitRow, needsNewer, note, openMenu, pageHead, panel, poll, textInput,
} from '../ui.js';
import { adminButton } from './performance.js';
import { messages } from '../lib/i18n.js';
import { keyed } from '../lib/page-key.js';

const tr = messages('devices.capture', {
  sub: 'Records what a maker’s app sends to a device while you change its settings, one labelled step at a time, and shows which bytes each step changed.',
  privacy: 'Only the devices you pick are recorded. Keys and mouse movements are left out, and so are sound, video and storage data. What a keyboard sends on its maker’s channel keeps only its length, unless you keep the keyboard’s answers.',
  noAnswer: 'The Candela service didn\'t answer within {s} s.',
  cantReach: 'Can\'t reach the Candela service.',
  answered: 'The service answered {status}',
  cancel: 'Cancel',
  handBack: 'Hand back',
  fansHeading: 'Hand back with these fans?',
  fansText: 'Nothing else changes the speed of some of these fans while Candela lets go: they stay as they are until Candela takes the device back.',
  letsGo: 'Candela lets go of {list}.',
  title: 'Device capture',
  importOne: 'Import…',
  importTitle: 'A capture file from Wireshark (pcap or pcapng, USBPcap or usbmon) or a Candela capture (.json)',
  loading: 'Loading…',
  toRecord: 'Devices to record',
  listAgain: 'List again',
  maker: 'Maker’s app and version',
  start: 'Start capture',
  handFirst: 'Hand it back first, so only the maker’s app drives it',
  newOne: 'New capture',
  newHint: 'Pick the device the maker’s app drives',
  'how.pick': 'Pick the device below. If Candela drives it, Candela hands it back first (or press Hand back now), so only the maker’s app drives it.',
  'how.start': 'Start, then open the maker’s app (if it was open, close and open it again, so it finds the device).',
  'how.step': 'In the maker’s app: before each change, type what you’re about to do and press Add step, then make the change.',
  'how.stop': 'Stop. Candela takes back what it handed back, and the list of changes shows which bytes each step changed.',
  stepExample: 'What you’ll change next, e.g. fan 1 → 50 %',
  nextStep: 'Next step',
  addStep: 'Add step',
  endStep: 'End step',
  stop: 'Stop and save',
  choiceFailed: 'The choice wasn’t kept',
  takeAfter: 'Take it back after the capture',
  recording: 'Recording',
  counts: 'Counts update every second',
  captures: 'Captures',
  keptWhere: 'Kept next to Candela’s settings',
  onlyHere: 'Device capture works only on the PC Candela runs on.',
  askFailed: 'Couldn\'t ask the service: {message}',
  endedWith: 'The capture ended by itself: {error}',
  ended: 'The capture ended by itself and was saved',
  tookBack: 'Candela took back {list}',
  isOff: 'Device capture is off',
  isOffText: 'Turn it on in Modules to record what a maker’s app sends to a device, so it can be added to Candela. Nothing else to install: on Windows it uses Windows’ own USB tracing (capturing needs administrator rights), on Linux usbmon.',
  openModules: 'Open Modules',
  'usbmon.load': 'Load usbmon with ',
  'usbmon.root': ', and run Candela as root while capturing.',
  'usbmon.access': 'Or give Candela read access until the PC restarts:',
  cantNow: 'Capturing isn’t possible right now.',
  notReady: 'The capture backend isn’t ready.',
  stillImport: 'You can still import captures made with Wireshark, and open, export and send the ones here.',
  listing: 'Listing USB devices…',
  noneListed: 'No devices listed: {why}',
  noneFound: 'No USB devices found.',
  supported: 'Supported by Candela',
  keyboardMouse: 'Keyboard or mouse',
  inputTitle: 'Keys and mouse movements are left out',
  reader: 'Card reader or scanner',
  readerTitle: 'What it reads is left out',
  driven: 'Candela drives it',
  handed: 'Handed back',
  handedTitle: 'Candela lets go of it until it is taken back',
  handBackTitle: 'Candela lets go of it now; the capture takes it back when it stops',
  takeBack: 'Take back',
  takeBackTitle: 'Candela opens it again and drives it',
  port: 'port {location}',
  drivenHint: 'Hand it back, so only the maker’s app drives it.',
  handedHint: 'Candela lets go of it: only the maker’s app drives it.',
  inputHint: 'How it moves isn’t recorded.',
  keysHint: 'What you type is left out, unless you keep its answers.',
  keepKeys: 'Keep the keyboard’s answers',
  keepKeysWarn: 'Keys you press while it records can then be in the capture, and in what you export or send.',
  cantTitle: 'Capturing isn’t possible right now (see above)',
  pickFirst: 'Pick a device first',
  handedList: 'Handed back: {list}',
  nothingOpen: 'Candela has nothing open on it now',
  handFailed: 'It wasn’t handed back',
  handing: 'Handing back…',
  takenList: 'Taken back: {list}',
  nothingHanded: 'Nothing was handed back on it',
  takeFailed: 'It wasn’t taken back',
  taking: 'Taking back…',
  started: 'Recording: add a step before each change',
  startFailed: 'The capture didn’t start.',
  starting: 'Starting…',
  recordingNames: 'Recording {names}',
  stepNow: 'Step {n}: {step}',
  noStep: 'No step yet: name the first change above, then make it.',
  time: 'Time',
  packets: 'Packets',
  inStep: 'In this step',
  size: 'Size',
  leftOutNow: 'Left out: {dropped}.',
  leftOutNone: 'Nothing left out so far.',
  full: 'The capture is full: stop it now. More packets are only counted.',
  handedFor: 'Handed back for this capture: {list}. Candela sends them nothing while it runs.',
  stepFailed: 'The step wasn’t added',
  stepEndFailed: 'The step didn’t end',
  savedTook: 'Capture saved. Candela took back {list}',
  savedOnly: 'Capture saved',
  stopFailed: 'The capture didn’t stop',
  saving: 'Saving…',
  listFailed: 'Couldn\'t list the captures: {message}',
  someUnread: 'Some files couldn’t be read:',
  noneYet: 'No captures yet. They appear here when you stop one, or import a file from Wireshark.',
  deleteOne: 'Delete the capture of {created}',
  delete: 'Delete',
  dataMissing: 'Data missing',
  open: 'Open',
  deleteAsk: 'Delete this capture?',
  deleteWhy: 'The capture of {devices} from {created} is deleted from Candela’s captures folder. Files you exported stay.',
  deleteYes: 'Delete capture',
  deleted: 'Capture deleted',
  deleteFailed: 'The capture wasn’t deleted',
  notCapture: '{name} isn’t a pcap, pcapng or Candela capture file',
  importFailed: '{name} wasn’t imported',
  reading: 'Reading…',
  noDescriptors: 'no descriptors in the file',
  busAddress: 'bus {bus}, address {address}',
  import: 'Import',
  importing: 'Importing…',
  importName: 'Import {name}',
  makersApp: 'Maker’s app',
  makersAppHelp: 'The app and its version that drove the devices while this was recorded.',
  pickImport: 'Pick the ones to import. Their traffic goes through the same privacy filter as a capture.',
  aboutDevices: 'About the devices',
  imported: 'Imported: {devices}',
  one: 'Capture',
  gone: 'No such capture',
  goneText: 'It may have been deleted.',
  all: 'All captures',
  openFailed: 'Couldn\'t open the capture: {message}',
  docTitle: '{devices} – Device capture – Candela',
  export: 'Export',
  send: 'Send to the developers',
  changed: 'What each step changed',
  changedHint: 'Bytes count from the report id, as in hidapi',
  noSteps: 'No steps.',
  details: 'Details',
  devices: 'Devices',
  recordedWith: 'Recorded with',
  etw: 'Windows’ USB tracing',
  keywords: 'Keywords ',
  events: 'Transfer events: {list}',
  leftOut: 'Left out',
  leftOutAll: '{dropped} ({n} in all)',
  nothing: 'Nothing',
  file: 'File',
  allMissing: 'The transfers came without their data',
  someMissing: 'Some transfers came without their data',
  whole: 'Whole capture',
  step: 'Step',
  newCommand: 'New command',
  nothingChanged: 'Nothing changed.',
  sendIt: 'Send it to the developers',
  sendHelp: 'Send to the developers downloads the capture file and opens a GitHub issue with the summary filled in. Drag the downloaded file into the issue, then submit it.',
  sendCheck: 'The USB serial number is taken out, but the maker’s app may read it another way. Look through the file before you send it: the issue is public.',
  noAddress: 'No issue address for this capture',
  downloaded: 'Downloaded {name}: drag it into the GitHub issue',
  'export.json': 'Capture file (.json)',
  'export.jsonText': 'Everything, for an issue report or to import again',
  'export.pcapng': 'For Wireshark (.pcapng)',
  'export.pcapngText': 'Step labels as packet comments',
  'export.replayGroup': 'Replay trace (.jsonl), for driver tests',
  'export.replay': 'Replay trace (.jsonl)',
  packetsTotal: 'Packets ({n})',
  earlier: 'Earlier',
  later: 'Later',
  device: 'Device',
  transfer: 'Transfer',
  data: 'Data',
  range: '{from} to {to} of {total}',
  noPackets: 'No packets.',
  packetsFailed: 'Couldn\'t read the packets: {message}',
  'ready.etw': 'Ready to capture with Windows’ own USB tracing.',
  'ready.usbmon': 'Ready to capture with usbmon.',
  'ready.other': 'Ready to capture with the system’s USB capture.',
  noStepOpen: { one: 'No step open ({n} step so far)', other: 'No step open ({n} steps so far)' },
  steps: { one: '{n} step', other: '{n} steps' },
  packetsN: { one: '{count} packet', other: '{count} packets' },
  transfers: { one: '{n} transfer', other: '{n} transfers' },
  inFormat: { one: '{n} device in this {format}', other: '{n} devices in this {format}' },
  inFile: { one: '{n} device in this file', other: '{n} devices in this file' },
  madeOn: '{source} (made on {system})',
  recordedOn: '{source} (recorded on {system})',
  commands: { one: '{n} command', other: '{n} commands' },
  commandsUnchanged: { one: '{n} command, {unchanged} unchanged', other: '{n} commands, {unchanged} unchanged' },
});

const sub = () => tr('sub');
const privacy = () => tr('privacy');

/** Text with `commands` in it, the commands as code. @param {string} text */
const withCode = (text) => String(text).split('`').map((part, i) => (i % 2 ? h('code', {}, part) : part));

/* ─── Upload (the import takes the file itself as the body) ─── */

/**
 * Posts a file as it is; the answer's JSON, or the service's error.
 * @param {string} path
 * @param {Blob} file
 */
async function upload(path, file) {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), LONG_TIMEOUT);
  let res, text;
  try {
    res = await fetch(path, { method: 'POST', body: file, cache: 'no-store', headers: { 'Content-Type': 'application/octet-stream' }, signal: ctrl.signal });
    text = await res.text();
  } catch {
    throw new Error(ctrl.signal.aborted ? tr('noAnswer', { s: LONG_TIMEOUT / 1000 }) : tr('cantReach'));
  } finally { clearTimeout(timer); }
  let data;
  try { data = text ? JSON.parse(text) : null; } catch { data = null; }
  if (!res.ok) throw new Error((isObj(data) && data.error) || tr('answered', { status: res.status }));
  return data;
}

/**
 * Asks before Candela hands devices back for a capture when a fan would stay at
 * one speed with nothing else to change it (the service's 409 has the plan, with
 * the fans elsewhere that follow their sensors and what else to know). Resolves
 * true to hand them back anyway.
 * @param {Record<string, any>} plan
 * @returns {Promise<boolean>}
 */
function confirmFans(plan) {
  const p = handBackPlan(plan);
  const names = membersOf(plan.together).map((m) => m.name);
  return new Promise((resolve) => {
    const answer = (v) => { resolve(v); dlg.close(); };
    const cancel = btn(tr('cancel'), () => answer(false));
    const ok = btn(tr('handBack'), () => answer(true), { primary: true });
    cancel.autofocus = true;
    const dlg = openDialog({
      heading: tr('fansHeading'),
      body: h('div', { class: 'stack' },
        h('p', { class: 'dlg-text' }, tr('fansText')),
        h('ul', { class: 'hb-list' }, p.fans.map((f) => h('li', {}, f.text)), p.following.map((t) => h('li', {}, t))),
        p.notes.length ? note(p.notes.map((n) => h('p', {}, n)), 'info') : null,
        names.length ? h('p', { class: 'help' }, tr('letsGo', { list: listText(names) })) : null),
      footer: [cancel, ok],
      onClose: () => resolve(false),
    });
  });
}

/**
 * Tells what an answer that handed back or took back says besides: the fans that
 * follow the sensors of what was handed back, and the notes (a device still
 * letting go, a maker's app still running).
 * @param {Record<string, any> | null | undefined} r
 */
function toastNotes(r) {
  for (const f of Array.isArray(r?.following) ? r.following : []) if (isObj(f) && f.text) toast(String(f.text), { kind: 'info' });
  for (const n of Array.isArray(r?.notes) ? r.notes : []) toast(sentence(n), { kind: 'warn' });
}

/** Starts the download of an export (the service names the file). */
function download(url, name) {
  const a = h('a', { href: keyed(url), download: name, hidden: true });
  document.body.append(a);
  a.click();
  a.remove();
}

PAGES.capture = {
  get title() { return tr('title'); },
  key: (rest) => `capture:${rest[0] || ''}`,
  mount(root, signal, rest = []) {
    if (rest[0]) return sessionView(root, signal, decodeURIComponent(rest[0]));
    return captureHome(root, signal);
  },
};

/* ═════════════════════════════ The page: readiness, a new capture, the captures ═════════════════════════════ */

function captureHome(root, signal) {
  const importBtn = btn(tr('importOne'), () => picker.click(), { icon: 'upload', title: tr('importTitle') });
  const picker = h('input', { type: 'file', accept: '.pcap,.pcapng,.json,application/json,application/vnd.tcpdump.pcap', hidden: true, 'aria-hidden': 'true', tabindex: '-1' });
  const head = pageHead(tr('title'), sub(), [importBtn, picker]);
  const top = h('div', { class: 'stack' });
  const body = h('div', { class: 'stack' }, h('p', { class: 'help' }, tr('loading')));
  root.append(head.el, top, body);

  let status = null;
  let devices = null;
  let devicesProblem = null;
  let built = false;
  const chosen = new Set();
  let note_ = '';

  /* New capture */
  const devList = h('div', { class: 'cap-devices', role: 'group', 'aria-label': tr('toRecord') });
  const refreshBtn = btn(tr('listAgain'), () => busy(refreshBtn, loadDevices), { sm: true, icon: 'refresh' });
  const noteInput = textInput({ value: '', label: tr('maker'), placeholder: 'L-Connect 3.1, iCUE 5.20…', maxlength: 200, live: true, onChange: (v) => { note_ = v; } });
  const startMsg = h('div');
  const startBtn = btn(tr('start'), () => start(), { primary: true, icon: 'play' });
  // Candela lets go of what it drives on the picked devices before the capture.
  const handFirst = h('input', { type: 'checkbox', checked: true });
  const handFirstRow = h('label', { class: 'inline', hidden: true }, handFirst,
    h('span', {}, tr('handFirst')));
  // A keyboard's answers on its maker's channel: only their length, unless kept.
  const keepKeys = h('input', { type: 'checkbox' });
  const keepKeysRow = h('div', { class: 'cap-keep-keys', hidden: true },
    h('label', { class: 'inline' }, keepKeys, h('span', {}, tr('keepKeys'))),
    h('p', { class: 'help warn-text' }, tr('keepKeysWarn')));
  const newPanel = panel(tr('newOne'), { tools: [refreshBtn], hint: tr('newHint') });
  newPanel.body.append(
    h('ol', { class: 'cap-howto' },
      h('li', {}, tr('how.pick')),
      h('li', {}, tr('how.start')),
      h('li', {}, tr('how.step')),
      h('li', {}, tr('how.stop'))),
    devList,
    h('label', { class: 'field cap-note' }, h('span', {}, tr('maker')), noteInput),
    handFirstRow,
    keepKeysRow,
    startMsg,
    h('div', { class: 'inline' }, startBtn));

  /* Running */
  const stepInput = h('input', { type: 'text', class: 'cap-step-input', maxlength: 200, placeholder: tr('stepExample'), 'aria-label': tr('nextStep'), spellcheck: 'false', autocomplete: 'off' });
  const stepBtn = btn(tr('addStep'), () => addStep(), { primary: true, icon: 'plus', type: 'submit' });
  const stepForm = h('form', { class: 'cap-step-form' }, stepInput, stepBtn);
  stepForm.addEventListener('submit', (e) => { e.preventDefault(); addStep(); });
  const stepNow = h('p', { class: 'cap-step-now', 'aria-live': 'polite' });
  const endStepBtn = btn(tr('endStep'), () => endStep(), { sm: true, ghost: true });
  const counters = h('dl', { class: 'cap-counters' });
  const runMsg = h('div', { class: 'stack' });
  const stopBtn = btn(tr('stop'), () => stop(), { primary: true, icon: 'stop' });
  // What Candela handed back for this capture, and whether it takes it back when it
  // ends (stopped here or by itself): the service keeps the choice.
  const handedText = h('p', { class: 'help' });
  const takeBackAfter = h('input', { type: 'checkbox', checked: true });
  let takeBackSaving = false;
  takeBackAfter.addEventListener('change', async () => {
    takeBackSaving = true;
    try {
      await api.post('/api/capture/take_back_after', { take_back: takeBackAfter.checked });
    } catch (e) {
      // Ended meanwhile (409): the status shows how.
      if (e?.status !== 409) reportError(e, tr('choiceFailed'));
    } finally { takeBackSaving = false; }
    loadStatus();
  });
  const handedRun = h('div', { class: 'stack', hidden: true }, handedText,
    h('label', { class: 'inline' }, takeBackAfter, h('span', {}, tr('takeAfter'))));
  const runPanel = panel(tr('recording'), { hint: tr('counts') });
  runPanel.body.append(stepForm, h('div', { class: 'inline' }, stepNow, endStepBtn), counters, runMsg, handedRun, h('div', { class: 'inline' }, stopBtn));

  /* Captures */
  const sessList = h('div', { class: 'cap-sessions' });
  const sessNotes = h('div', { class: 'stack cap-notes' });
  const sessPanel = panel(tr('captures'), { hint: tr('keptWhere') });
  sessPanel.body.append(sessNotes, sessList);

  async function loadStatus() {
    let st;
    try { st = await apiMaybe('/api/capture/status'); } catch (e) {
      if (!status) fill(body, e.status === 403 ? note(tr('onlyHere'), 'info') : note(tr('askFailed', { message: e.message }), 'bad'));
      return;
    }
    if (signal.aborted) return;
    if (st === null) { fill(body, needsNewer(tr('title'))); return; }
    const was = status;
    status = st;
    if (!st.installed) { built = false; renderOff(); return; }
    if (!built) {
      built = true;
      fill(body, newPanel.el, runPanel.el, sessPanel.el);
      loadDevices();
      loadSessions();
    }
    renderTop();
    renderRun();
    // A capture that ended (stopped here, by itself, or elsewhere) shows in the list,
    // and the devices show whether what it handed back was taken back.
    if (was?.running && !st.running) { loadSessions(); loadDevices(); }
    tellEnded(was, st);
  }

  /** The capture whose ending (and whose take-back) this page told, by id. */
  let toldEnd = '';
  let toldTaken = '';
  /**
   * A capture this page saw running that ended by itself (an hour passed, the
   * capture device went away): says how it went, then what Candela took back for
   * it once that is done (it runs after the capture is saved).
   */
  function tellEnded(was, st) {
    const last = isObj(st?.last) ? st.last : null;
    if (!last?.id || last.by_itself !== true) return;
    if (toldEnd !== last.id && isObj(was?.running) && was.running.id === last.id) {
      toldEnd = last.id;
      if (last.error) toast(tr('endedWith', { error: sentence(last.error) }), { kind: 'error' });
      else toast(tr('ended'), { kind: 'ok' });
    }
    if (toldEnd === last.id && toldTaken !== last.id && last.taking_back !== true && Array.isArray(last.taken_back)) {
      toldTaken = last.id;
      const taken = membersOf(last.taken_back).map((m) => m.name);
      if (taken.length) toast(tr('tookBack', { list: listText(taken) }), { kind: 'ok' });
      for (const n of Array.isArray(last.notes) ? last.notes : []) toast(sentence(n), { kind: 'warn' });
      loadDevices();
    }
  }

  function renderOff() {
    fill(top);
    fill(body, emptyState(tr('isOff'),
      tr('isOffText'),
      h('a', { class: 'btn primary', href: '#/modules/capture' }, icon('modules'), h('span', {}, tr('openModules')))));
    importBtn.disabled = true;
  }

  /** What capturing needs here, and the way to it. */
  function renderTop() {
    importBtn.disabled = false;
    const b = isObj(status?.backend) ? status.backend : {};
    const key = JSON.stringify(b);
    if (top.dataset.key === key) return;
    top.dataset.key = key;
    const parts = [];
    if (!b.ready) {
      const advice = [];
      const adminMsg = h('div');
      if (b.platform === 'linux' && b.method === 'usbmon') {
        advice.push(h('p', {}, tr('usbmon.load'), h('code', {}, 'sudo modprobe usbmon'), tr('usbmon.root')));
        const command = typeof b.command === 'string' ? b.command : '';
        if (command) {
          advice.push(h('p', {}, tr('usbmon.access')),
            h('div', { class: 'inline', 'data-part': 'access-command' }, h('code', {}, command), copyBtn(command)));
        }
      }
      const links = (Array.isArray(b.links) ? b.links : []).filter((l) => isObj(l) && /^https:\/\//.test(String(l.url)));
      const admin = b.rights === false ? adminButton(adminMsg) : null;
      parts.push(note([
        h('strong', {}, tr('cantNow')),
        h('span', {}, sentence(b.problem || tr('notReady'))),
        ...advice,
        links.length || admin ? h('div', { class: 'inline' }, admin, ...links.map((l) => h('a', { class: 'btn sm', href: l.url, target: '_blank', rel: 'noopener noreferrer' }, icon('external'), h('span', {}, l.label)))) : null,
        adminMsg,
        h('span', { class: 'help' }, tr('stillImport')),
      ], 'warn'));
    } else {
      parts.push(note(tr(b.method === 'etw' ? 'ready.etw' : b.method === 'usbmon' ? 'ready.usbmon' : 'ready.other'), 'ok'));
    }
    parts.push(h('p', { class: 'help cap-privacy' }, icon('info'), h('span', {}, privacy())));
    fill(top, ...parts);
  }

  /* ─── New capture ─── */

  async function loadDevices() {
    try {
      const d = await api.get('/api/capture/devices');
      devices = Array.isArray(d?.devices) ? d.devices.filter(isObj) : [];
      devicesProblem = d?.problem || null;
    } catch (e) {
      devices = [];
      devicesProblem = e.message;
    }
    for (const id of [...chosen]) if (!devices.some((x) => x.id === id)) chosen.delete(id);
    if (!signal.aborted) renderDevices();
  }

  function renderDevices() {
    fill(devList);
    if (devices === null) { devList.append(h('p', { class: 'help cap-empty' }, tr('listing'))); return; }
    if (!devices.length) {
      devList.append(h('p', { class: 'help cap-empty' }, devicesProblem ? tr('noneListed', { why: devicesProblem }) : tr('noneFound')));
    }
    for (const d of devices) {
      const nameId = `capn-${d.id}`;
      const cb = h('input', { type: 'checkbox', checked: chosen.has(d.id), 'aria-labelledby': nameId, 'aria-describedby': `capd-${d.id}` });
      cb.addEventListener('change', () => { if (cb.checked) chosen.add(d.id); else chosen.delete(d.id); renderStartState(); });
      // What Candela has open on it: driven now, or handed back (until taken back).
      const driven = d.candela_uses === true;
      const handed = !driven && d.handed_back === true;
      const badges = [
        d.known ? badge(tr('supported'), 'ok') : null,
        d.private_input === true ? (d.reader === true ? badge(tr('reader'), '', { title: tr('readerTitle') }) : badge(tr('keyboardMouse'), '', { title: tr('inputTitle') })) : null,
        driven ? badge(tr('driven'), 'warn') : null,
        handed ? badge(tr('handed'), '', { title: tr('handedTitle') }) : null,
      ];
      const action = driven
        ? btn(tr('handBack'), () => handBackRow(d, action), { sm: true, icon: 'unlink', title: tr('handBackTitle') })
        : handed ? btn(tr('takeBack'), () => takeBackRow(d, action), { sm: true, icon: 'link', title: tr('takeBackTitle') }) : null;
      devList.append(h('label', { class: ['cap-dev', driven && 'busy'] }, cb,
        h('span', { class: 'cap-dev-main' },
          h('span', { class: 'cap-dev-name', id: nameId }, d.name || d.product || usbIds(d), ...badges),
          h('span', { class: 'cap-dev-sub', id: `capd-${d.id}` },
            [d.vendor || d.manufacturer, usbIds(d), d.location ? tr('port', { location: d.location }) : null].filter(Boolean).join(' · '),
            driven ? h('span', { class: 'warn-text' }, ` · ${tr('drivenHint')}`) : null,
            handed ? ` · ${tr('handedHint')}` : null,
            d.keyboard === true ? ` · ${tr('keysHint')}` : d.private_input === true && d.reader !== true ? ` · ${tr('inputHint')}` : null),
          action ? h('span', { class: 'inline' }, action) : null)));
    }
    renderStartState();
  }

  function renderStartState() {
    const ready = !!status?.backend?.ready;
    startBtn.disabled = !ready || !chosen.size || !!status?.running;
    startBtn.title = !ready ? tr('cantTitle') : !chosen.size ? tr('pickFirst') : '';
    handFirstRow.hidden = !(devices || []).some((d) => chosen.has(d.id) && d.candela_uses === true);
    keepKeysRow.hidden = !(devices || []).some((d) => chosen.has(d.id) && d.keyboard === true);
    if (keepKeysRow.hidden) keepKeys.checked = false;
  }

  /** Hands back what Candela drives on a device now, until the capture stops. */
  async function handBackRow(d, button) {
    let confirm = false;
    for (let tries = 0; tries < 2; tries++) {
      let plan = null;
      await busy(button, async () => {
        try {
          const r = await api.post('/api/capture/hand_back', { devices: [d.id], confirm }, { timeout: LONG_TIMEOUT });
          const names = membersOf(r?.handed_back).map((m) => m.name);
          toast(names.length ? tr('handedList', { list: listText(names) }) : tr('nothingOpen'), { kind: 'ok' });
          toastNotes(r);
        } catch (e) {
          if (e?.status === 409 && e.data?.needs_confirm) plan = e.data;
          else reportError(e, tr('handFailed'));
        }
      }, tr('handing'));
      if (!plan || !(await confirmFans(plan))) break;
      confirm = true;
    }
    loadDevices();
  }

  /** Takes back what was handed back on a device, with what went with it. */
  async function takeBackRow(d, button) {
    await busy(button, async () => {
      try {
        const r = await api.post('/api/capture/take_back', { devices: [d.id] }, { timeout: LONG_TIMEOUT });
        const names = membersOf(r?.taken_back).map((m) => m.name);
        toast(names.length ? tr('takenList', { list: listText(names) }) : tr('nothingHanded'), { kind: 'ok' });
        toastNotes(r);
      } catch (e) { reportError(e, tr('takeFailed')); }
    }, tr('taking'));
    loadDevices();
  }

  async function start() {
    fill(startMsg);
    let confirm = false;
    for (let tries = 0; tries < 2; tries++) {
      let plan = null;
      await busy(startBtn, async () => {
        try {
          const r = await api.post('/api/capture/start', { devices: [...chosen], note: note_.trim(), hand_back: handFirst.checked, confirm, keep_keyboard_answers: !keepKeysRow.hidden && keepKeys.checked }, { timeout: LONG_TIMEOUT });
          toast(tr('started'), { kind: 'ok' });
          toastNotes(r);
          await loadStatus();
          stepInput.focus();
        } catch (e) {
          // A fan would stay at one speed while Candela lets go: asked first.
          if (e?.status === 409 && e.data?.needs_confirm) { plan = e.data; return; }
          fill(startMsg, note([h('strong', {}, tr('startFailed')), h('span', {}, sentence(e.message))], 'bad'));
          if (e.status === 404) loadDevices();
        }
      }, tr('starting'));
      if (!plan || !(await confirmFans(plan))) return;
      confirm = true;
    }
  }

  /* ─── Running ─── */

  function renderRun() {
    const run = isObj(status?.running) ? status.running : null;
    newPanel.el.hidden = !!run;
    runPanel.el.hidden = !run;
    renderStartState();
    if (!run) return;
    const lv = isObj(run.live) ? run.live : {};
    const names = Array.isArray(run.devices) ? run.devices.join(', ') : '';
    runPanel.el.querySelector('.panel-head h2').textContent = names ? tr('recordingNames', { names }) : tr('recording');
    stepNow.textContent = lv.step ? tr('stepNow', { n: num(lv.steps), step: lv.step }) : num(lv.steps) ? tr('noStepOpen', { n: num(lv.steps) }) : tr('noStep');
    endStepBtn.hidden = !lv.step;
    const dropped = droppedText(lv.dropped);
    fill(counters,
      h('div', {}, h('dt', {}, tr('time')), h('dd', {}, fmtDuration(lv.elapsed_us))),
      h('div', {}, h('dt', {}, tr('packets')), h('dd', {}, fmtCount(lv.packets))),
      h('div', {}, h('dt', {}, tr('inStep')), h('dd', {}, fmtCount(lv.step_packets))),
      h('div', {}, h('dt', {}, tr('size')), h('dd', {}, fmtBytes(lv.bytes))));
    fill(runMsg,
      h('p', { class: 'help' }, dropped ? tr('leftOutNow', { dropped }) : tr('leftOutNone')),
      lv.full ? note(tr('full'), 'warn') : null);
    const handed = membersOf(run.handed_back).map((m) => m.name);
    handedRun.hidden = !handed.length;
    handedText.textContent = handed.length ? tr('handedFor', { list: listText(handed) }) : '';
    if (!takeBackSaving && typeof run.take_back === 'boolean') takeBackAfter.checked = run.take_back;
  }

  async function addStep() {
    const label = stepInput.value.trim();
    if (!label) { stepInput.focus(); return; }
    await busy(stepBtn, async () => {
      try {
        await api.post('/api/capture/step', { label });
        stepInput.value = '';
        await loadStatus();
      } catch (e) { reportError(e, tr('stepFailed')); }
    });
    stepInput.focus();
  }

  async function endStep() {
    try { await api.post('/api/capture/step', { end: true }); await loadStatus(); } catch (e) { reportError(e, tr('stepEndFailed')); }
    stepInput.focus();
  }

  async function stop() {
    await busy(stopBtn, async () => {
      try {
        // Unticked, what was handed back for it stays handed back (the Devices page
        // takes it back). Just after the capture ended by itself, this answers for it.
        const r = await api.post('/api/capture/stop', { take_back: takeBackAfter.checked }, { timeout: LONG_TIMEOUT });
        const id = r?.session?.id;
        if (id) { toldEnd = id; toldTaken = id; }
        const taken = membersOf(r?.taken_back).map((m) => m.name);
        toast(taken.length ? tr('savedTook', { list: listText(taken) }) : tr('savedOnly'), { kind: 'ok' });
        toastNotes(r);
        await loadStatus();
        if (id) location.hash = pageHref('capture', id);
      } catch (e) { reportError(e, tr('stopFailed')); }
    }, tr('saving'));
  }

  /* ─── The captures ─── */

  async function loadSessions() {
    let d;
    try { d = await api.get('/api/capture/sessions'); } catch (e) {
      fill(sessList, note(tr('listFailed', { message: e.message }), 'bad'));
      return;
    }
    if (signal.aborted) return;
    const list = Array.isArray(d?.sessions) ? d.sessions.filter(isObj) : [];
    const notes = Array.isArray(d?.notes) ? d.notes : [];
    fill(sessNotes, notes.length ? note([h('strong', {}, tr('someUnread')), h('ul', {}, notes.map((n) => h('li', {}, n)))], 'warn') : null);
    fill(sessList);
    if (!list.length) {
      sessList.append(h('p', { class: 'help' }, tr('noneYet')));
      return;
    }
    for (const s of list) sessList.append(sessionRow(s));
  }

  function sessionRow(s) {
    const del = iconBtn('trash', tr('deleteOne', { created: fmtWhen(s.created) }), () => removeSession(s, del), { class: 'danger', title: tr('delete') });
    return h('div', { class: 'cap-session' },
      h('a', { class: 'cap-s-main', href: pageHref('capture', s.id) },
        h('span', { class: 'cap-s-name' }, devicesText(s.devices),
          s.data_problem ? [' ', badge(tr('dataMissing'), 'warn', { title: s.data_problem })] : null),
        h('span', { class: 'cap-s-sub' }, [fmtWhen(s.created), tr('steps', { n: num(s.steps) }), tr('packetsN', { n: num(s.packets), count: fmtCount(s.packets) }), fmtBytes(s.size), sourceText(s.source)].join(' · ')),
        s.note ? h('span', { class: 'cap-s-sub' }, s.note) : null),
      h('div', { class: 'cap-s-tools' }, h('a', { class: 'btn sm', href: pageHref('capture', s.id) }, h('span', {}, tr('open'))), del));
  }

  async function removeSession(s, button) {
    const ok = await confirmDialog({ title: tr('deleteAsk'), message: tr('deleteWhy', { devices: devicesText(s.devices), created: fmtWhen(s.created) }), confirm: tr('deleteYes') });
    if (!ok) return;
    await busy(button, async () => {
      try {
        await api.del(`/api/capture/sessions/${enc(s.id)}`);
        toast(tr('deleted'), { kind: 'ok' });
        loadSessions();
      } catch (e) { reportError(e, tr('deleteFailed')); }
    });
  }

  /* ─── Import ─── */

  picker.addEventListener('change', async () => {
    const file = picker.files?.[0];
    picker.value = '';
    if (!file) return;
    const kind = sniffCapture(new Uint8Array(await file.slice(0, 64).arrayBuffer()));
    if (!kind) { toast(tr('notCapture', { name: file.name }), { kind: 'error' }); return; }
    await busy(importBtn, async () => {
      try {
        const r = await upload('/api/capture/import', file);
        if (isObj(r?.session)) { imported(r.session); return; }
        if (Array.isArray(r?.devices)) chooseImport(file, r);
      } catch (e) { reportError(e, tr('importFailed', { name: file.name })); }
    }, tr('reading'));
  });

  /** A Wireshark file holds several devices: the user picks which to import. */
  function chooseImport(file, survey) {
    const devs = survey.devices.filter(isObj);
    const picked = new Set(devs.filter((d) => d.vid && !d.private_input && num(d.transfers) > 0).map((d) => d.key));
    const msg = h('div');
    const noteField = h('input', { type: 'text', maxlength: 200, placeholder: 'L-Connect 3.1', spellcheck: 'false', autocomplete: 'off' });
    const rows = devs.map((d) => pickRow({
      checked: picked.has(d.key),
      heading: d.name || usbIds(d),
      description: [d.vendor, d.vid ? usbIds(d) : tr('noDescriptors'), tr('busAddress', { bus: d.bus, address: d.address }), tr('transfers', { n: num(d.transfers) }), (d.interfaces || []).join(', ')].filter(Boolean).join(' · '),
      end: d.private_input === true ? badge(tr(d.reader === true ? 'reader' : 'keyboardMouse')) : null,
      onChange: (on) => { if (on) picked.add(d.key); else picked.delete(d.key); go.disabled = !picked.size; },
    }));
    const go = btn(tr('import'), null, { primary: true, type: 'submit', disabled: !picked.size });
    const send = async () => {
      if (!picked.size) return;
      fill(msg);
      await busy(go, async () => {
        try {
          const q = `devices=${enc([...picked].join(','))}${noteField.value.trim() ? `&note=${enc(noteField.value.trim())}` : ''}`;
          const r = await upload(`/api/capture/import?${q}`, file);
          dlg.close();
          if (isObj(r?.session)) imported(r.session);
        } catch (e) { fill(msg, note(sentence(e.message), 'bad')); }
      }, tr('importing'));
    };
    noteField.autofocus = true;
    const dlg = openDialog({
      heading: tr('importName', { name: file.name }),
      size: 'm',
      body: html`<div class="stack">
        <cd-form>${kitRow(tr('makersApp'), noteField, tr('makersAppHelp'))}</cd-form>
        <div class="dlg-part">
          <div class="dlg-part-head"><h3>${survey.format ? tr('inFormat', { n: devs.length, format: survey.format }) : tr('inFile', { n: devs.length })} ${infoTip(tr('pickImport'), tr('aboutDevices'))}</h3></div>
          <ul class="kit-picks">${rows}</ul>
        </div>
        ${msg}
      </div>`,
      footer: [btn(tr('cancel'), () => dlg.close()), go],
      submit: send,
    });
  }

  function imported(s) {
    toast(tr('imported', { devices: devicesText(s.devices) }), { kind: 'ok' });
    location.hash = pageHref('capture', s.id);
  }

  on('reconnected', () => loadStatus(), signal);
  // Once a second while a capture runs or what was handed back for one that ended
  // is being taken back; otherwise only now and then, for the readiness.
  let last = 0;
  poll(async () => {
    if (status?.running || status?.last?.taking_back === true || Date.now() - last > 10000) { last = Date.now(); await loadStatus(); }
  }, 1000, signal);
}

/* ═════════════════════════════ One capture: what each step changed ═════════════════════════════ */

function sessionView(root, signal, id) {
  const head = pageHead(tr('one'), '', [], { crumbs: [{ label: tr('title'), href: pageHref('capture') }] });
  const body = h('div', { class: 'stack' }, h('p', { class: 'help' }, tr('loading')));
  root.append(head.el, body);
  let view = null;

  async function load() {
    try { view = await api.get(`/api/capture/sessions/${enc(id)}`); } catch (e) {
      fill(body, e.status === 404 && !e.missing
        ? emptyState(tr('gone'), tr('goneText'), h('a', { class: 'btn', href: pageHref('capture') }, tr('all')))
        : note(tr('openFailed', { message: e.message }), 'bad'));
      return;
    }
    if (!signal.aborted) render();
  }

  function render() {
    const s = isObj(view?.session) ? view.session : {};
    const cap = isObj(view?.capture) ? view.capture : {};
    document.title = tr('docTitle', { devices: devicesText(s.devices) });
    head.setTitle(devicesText(s.devices));
    head.setSub([fmtWhen(s.created), fmtDuration(s.duration_us), tr('steps', { n: num(s.steps) }), tr('packetsN', { n: num(s.packets), count: fmtCount(s.packets) }), sourceText(s.source)].join(' · '));
    const exportBtn = btn(tr('export'), (e) => exportMenu(/** @type {HTMLElement} */ (e.currentTarget), s, cap), { icon: 'download' });
    exportBtn.setAttribute('aria-haspopup', 'menu');
    exportBtn.setAttribute('aria-expanded', 'false');
    const sendBtn = btn(tr('send'), () => send(s), { primary: true, icon: 'external', disabled: !view?.send?.url });
    const delBtn = btn(tr('delete'), () => remove(s, delBtn), { icon: 'trash', danger: true });
    fill(head.actionsEl, exportBtn, sendBtn, delBtn);

    const changes = Array.isArray(view?.changes) ? view.changes.filter(isObj) : [];
    const stepsPanel = panel(tr('changed'), { hint: tr('changedHint') });
    stepsPanel.body.append(...(changes.length ? changes.map(stepBlock) : [h('p', { class: 'help' }, tr('noSteps'))]));

    const devs = Array.isArray(cap.devices) ? cap.devices.filter(isObj) : (Array.isArray(s.devices) ? s.devices : []);
    const dropped = droppedText(s.dropped);
    const notes = Array.isArray(cap.notes) ? cap.notes : [];
    const etw = etwText(cap.etw);
    const details = panel(tr('details'));
    fill(details.body, h('dl', { class: 'kv' },
      h('dt', {}, tr('devices')), h('dd', {}, devs.map((d, i) => h('div', {}, `${i + 1}. ${d.name || usbIds(d)}${d.vendor ? ` (${d.vendor})` : ''} `, h('code', {}, usbIds(d))))),
      s.note ? [h('dt', {}, tr('makersApp')), h('dd', {}, s.note)] : null,
      h('dt', {}, tr('recordedWith')), h('dd', {}, s.platform ? tr(s.source === 'import' ? 'madeOn' : 'recordedOn', { source: sourceText(s.source), system: platformName(s.platform) }) : sourceText(s.source)),
      etw ? [h('dt', {}, tr('etw')), h('dd', {},
        h('div', {}, tr('keywords'), h('code', {}, etw.keywords), etw.names ? ` (${etw.names})` : null),
        h('div', {}, etw.data),
        etw.events.length ? h('div', { class: 'help' }, tr('events', { list: etw.events.join('; ') })) : null)] : null,
      h('dt', {}, tr('leftOut')), h('dd', {}, dropped ? tr('leftOutAll', { dropped, n: fmtCount(s.dropped_total) }) : tr('nothing')),
      h('dt', {}, tr('file')), h('dd', {}, `${fmtBytes(s.size)}, `, h('code', {}, exportName(s.id, 'json')))),
    notes.length ? note(h('ul', {}, notes.map((n) => h('li', {}, n)))) : null,
    h('p', { class: 'help cap-privacy' }, icon('info'), h('span', {}, privacy())));

    // Said first and plainly: a capture without its data can't show what changed.
    const missing = s.data_problem
      ? note([h('strong', {}, noneWithData(cap.etw) ? tr('allMissing') : tr('someMissing')),
        h('span', {}, withCode(s.data_problem))], 'warn')
      : null;
    fill(body, missing, sendHelp(), stepsPanel.el, details.el, packetsPanel(s));
  }

  function stepBlock(st) {
    const list = Array.isArray(st.changes) ? st.changes.filter(isObj) : [];
    const volatile = Array.isArray(st.volatile) ? st.volatile : [];
    const title = st.step === null || st.step === undefined ? st.label || tr('whole') : `${num(st.step) + 1}. ${st.label || tr('step')}`;
    return h('section', { class: 'cap-step' },
      h('div', { class: 'cap-step-head' }, h('h3', {}, title),
        h('span', { class: 'help' }, num(st.unchanged) ? tr('commandsUnchanged', { n: num(st.commands), unchanged: fmtCount(st.unchanged) }) : tr('commands', { n: num(st.commands) }))),
      list.length
        ? h('ul', { class: 'cap-changes' }, list.map((c) => h('li', { class: c.bytes?.some((b) => b.label_match !== undefined && b.label_match !== null) ? 'match' : null },
          c.bytes?.some((b) => b.label_match !== undefined && b.label_match !== null) ? icon('check') : h('span', { class: 'cap-dot', 'aria-hidden': 'true' }),
          h('span', {}, c.text || `${c.channel}: ${c.before} → ${c.after}`),
          c.new ? badge(tr('newCommand'), 'line') : null)))
        : h('p', { class: 'help' }, tr('nothingChanged')),
      volatile.length ? h('ul', { class: 'cap-volatile' }, volatile.map((v) => h('li', {}, v))) : null);
  }

  function sendHelp() {
    if (!view?.send?.url) return null;
    return note([h('strong', {}, tr('sendIt')),
      h('span', {}, tr('sendHelp')),
      h('span', {}, tr('sendCheck'))], '', 'info');
  }

  function send(s) {
    const url = String(view?.send?.url || '');
    if (!/^https:\/\/github\.com\//.test(url)) { toast(tr('noAddress'), { kind: 'error' }); return; }
    download(exportUrl(s.id, 'json'), exportName(s.id, 'json'));
    window.open(url, '_blank', 'noopener,noreferrer');
    toast(tr('downloaded', { name: exportName(s.id, 'json') }), { kind: 'ok', timeout: 9000 });
  }

  function exportMenu(anchor, s, cap) {
    const devs = Array.isArray(cap.devices) ? cap.devices.filter(isObj) : [];
    const items = [
      { label: tr('export.json'), detail: tr('export.jsonText'), icon: 'download', onSelect: () => download(exportUrl(s.id, 'json'), exportName(s.id, 'json')) },
      { label: tr('export.pcapng'), detail: tr('export.pcapngText'), icon: 'download', onSelect: () => download(exportUrl(s.id, 'pcapng'), exportName(s.id, 'pcapng')) },
    ];
    if (devs.length) items.push({ group: tr('export.replayGroup') });
    devs.forEach((d, i) => items.push({ label: devs.length > 1 ? `${d.name || usbIds(d)}` : tr('export.replay'), detail: usbIds(d), icon: 'download', onSelect: () => download(exportUrl(s.id, 'replay', i), exportName(s.id, 'replay', i)) }));
    openMenu(anchor, items, { align: 'end' });
  }

  async function remove(s, button) {
    const ok = await confirmDialog({ title: tr('deleteAsk'), message: tr('deleteWhy', { devices: devicesText(s.devices), created: fmtWhen(s.created) }), confirm: tr('deleteYes') });
    if (!ok) return;
    await busy(button, async () => {
      try {
        await api.del(`/api/capture/sessions/${enc(s.id)}`);
        toast(tr('deleted'), { kind: 'ok' });
        location.hash = pageHref('capture');
      } catch (e) { reportError(e, tr('deleteFailed')); }
    });
  }

  /** The packets, a page at a time, on demand. */
  function packetsPanel(s) {
    const total = num(view?.packets_total ?? s.packets);
    const PAGE = 200;
    let from = 0;
    const box = h('div', { class: 'stack' });
    const det = h('details', { class: 'more pad' }, h('summary', {}, icon('chev'), tr('packetsTotal', { n: fmtCount(total) })), h('div', { class: 'more-body' }, box));
    const loadPage = async () => {
      fill(box, h('p', { class: 'help' }, tr('loading')));
      try {
        const r = await api.get(`/api/capture/sessions/${enc(s.id)}?from=${from}&limit=${PAGE}`);
        const rows = Array.isArray(r?.packets) ? r.packets : [];
        const prev = btn(tr('earlier'), () => { from = Math.max(0, from - PAGE); loadPage(); }, { sm: true, disabled: from === 0 });
        const next = btn(tr('later'), () => { from += PAGE; loadPage(); }, { sm: true, disabled: from + rows.length >= total });
        fill(box,
          h('div', { class: 'table-wrap cap-packets' }, h('table', { class: 'table' },
            h('thead', {}, h('tr', {}, h('th', { class: 'num' }, tr('time')), h('th', {}, tr('device')), h('th', {}, tr('step')), h('th', {}, tr('transfer')), h('th', {}, tr('data')))),
            h('tbody', {}, rows.map((p) => h('tr', {},
              h('td', { class: 'num' }, `${fmtNum(num(p.t_us) / 1e6, 3)} s`),
              h('td', {}, String(num(p.dev) + 1)),
              h('td', {}, typeof p.step === 'number' ? String(p.step + 1) : '–'),
              h('td', {}, [p.type, p.dir, p.report ? `${p.report}${typeof p.report_id === 'number' ? ` ${p.report_id.toString(16).toUpperCase().padStart(2, '0')}` : ''}` : null, typeof p.ep === 'number' ? `ep ${p.ep}` : null].filter(Boolean).join(' · ')),
              h('td', {}, h('code', { class: 'cap-hex' }, p.data || p.setup || ''))))))),
          h('div', { class: 'inline' }, prev, next, h('span', { class: 'help' }, rows.length ? tr('range', { from: fmtCount(from + 1), to: fmtCount(from + rows.length), total: fmtCount(total) }) : tr('noPackets'))));
      } catch (e) { fill(box, note(tr('packetsFailed', { message: e.message }), 'bad')); }
    };
    det.addEventListener('toggle', () => { if (det.open && !box.childElementCount) loadPage(); });
    return h('section', { class: 'panel' }, det);
  }

  load();
}

/** The service's messages start in lower case; on the page they are sentences. */
function sentence(text) {
  const t = String(text || '').trim();
  if (!t) return '';
  const s = t.charAt(0).toUpperCase() + t.slice(1);
  return /[.!?…)]$/.test(s) ? s : `${s}.`;
}
