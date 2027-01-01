// @ts-check
// What Settings shows of this PC (`/api/system`): how Candela starts when you
// sign in (`PUT /api/system/autostart`, `startup` of /api/settings) with
// administrator rights, and the tray icon (`/api/tray`) on General; the drivers
// and programs Candela uses (installed from here: `POST /api/system/install`) and
// other lighting programs that fight over the same devices
// (`POST /api/conflicts/stop`), with whether they start with Windows
// (`POST /api/conflicts/autostart`) and whether Candela keeps them stopped
// (`POST /api/conflicts/keep-stopped`), each in a side sheet of This PC. All of it
// is this PC's: another computer sees what each part is, and the PC Candela runs
// on changes it.

import { html, nothing, signal } from '../../base/lit.js';
import { api, apiMaybe, LONG_TIMEOUT } from '../../lib/api.js';
import { isObj } from '../../lib/util.js';
import { humanize } from '../../lib/format.js';
import { choiceLabel } from '../../lib/quick.js';
import { installDialog, jobBadge, startedText } from '../../lib/installs.js';
import { loadDevices } from '../../core.js';
import { refreshStatus } from '../../shell.js';
import { installJob } from '../../install-job.js';
import { toast } from '../../kit/toast.js';
import { confirmDialog } from '../../kit/dialog.js';
import '../../kit/select.js';
import '../../kit/number.js';
import '../../kit/switch.js';
import '../../kit/button.js';
import '../../kit/display.js';
import { olderNote, outsideLink, settingRow } from './parts.js';
import { privateText } from '../../kit/secret.js';
import { systemPart, systemSaid } from '../../lib/system-words.js';
import { codeOf, opener, row, switchRow, val } from './board.js';
import { Source } from './source.js';
import { t as words, here, save, setSetting, value } from './store.js';
import { valueOptions, valuePicker } from './values.js';
import { formatList, messages } from '../../lib/i18n.js';
import { askForAdmin } from '../../admin.js';

const tr = messages('settings.system', {
  startAtLogin: 'Start at login',
  withWindows: 'Start with Windows',
  modeOff: 'Off',
  modeUser: 'Without administrator rights',
  modeUserText: 'No RAM lighting, motherboard fan control, CPU temperature or graphics card tuning.',
  modeAdmin: 'With administrator rights',
  modeAdminText: 'Everything works. Windows asks once to set this up.',
  recommended: 'With administrator rights (recommended)',
  needsAdminAccount: 'Needs an administrator account.',
  waiting: 'Waiting for Windows… confirm the prompt if one appears.',
  modeSaidOff: 'Candela no longer starts with Windows',
  modeSaidOn: 'Candela starts with Windows',
  adminNext: 'Candela starts with administrator rights from the next sign-in; restart it now to use them',
  taskDisabled: 'The login task “{n}” is turned off in the Task Scheduler, so it starts nothing. Choose “With administrator rights” to set it up again.',
  taskUnreadable: 'Candela couldn’t read its login task “{n}”, so it can’t check what the task starts. Set it up again to be sure it starts this copy (Windows may ask first).',
  setUpAgain: 'Set it up again',
  setUpAgainSaid: 'The login task is set up again for this copy of Candela',
  entryDisabled: 'Candela’s startup entry is switched off under Startup apps (Task Manager or Settings). Choose a setting here to switch it back on.',
  elsewhere: 'Start with Windows starts a Candela in another folder: {path}. Choose a setting here to start this copy instead.',
  notAdminAccount: 'This Windows account isn’t an administrator, so Candela can only start without administrator rights.',
  linuxText: 'A systemd user service: set it up as “Install on Linux” in Candela’s user guide describes, then run',
  linuxUnit: 'systemd user service candela.service',
  windowsOnly: 'Starting with the system is set up on Windows only.',
  trayIcon: 'Tray icon',
  trayIconText: 'In the taskbar, under the ^ arrow.',
  trayIconHelp: 'Click it for Candela’s window, right-click it for lighting, profiles and the service. It comes up at sign-in and whenever Candela Service starts. Off: open Candela from the Start menu. An alert still brings it up.',
  trayIconOn: 'Candela’s icon is in the notification area, under the ^ arrow',
  trayIconOff: 'The icon no longer comes up with Candela. Choose Quit in its menu to remove it now.',
  appDisabledShort: 'Off under Startup apps',
  appDisabled: 'The app’s startup entry is switched off under Startup apps, so the icon comes up only once Candela Service has started. Turn the switch off and on again to switch the entry back on.',
  window: 'Window at sign-in',
  windowText: 'Off: only the tray icon comes up. The lighting starts either way.',
  windowSaidOn: 'Candela’s window opens when it starts with Windows',
  windowSaidOff: 'Candela starts with Windows in the notification area only',
  delay: 'Start-up delay',
  delayWait: 'Wait before opening the devices; 0 starts at once.',
  delayHelp: 'For PCs where a device or another driver needs a moment after Windows starts: Candela waits this long before it opens the devices and lights them. Started by hand later, Candela never waits.',
  delaySaid: 'Candela waits {s} s after sign-in before it opens the devices',
  delaySaidNone: 'Candela opens the devices right away',
  admin: 'Administrator rights',
  adminHelp: 'RAM lighting, motherboard fans, the CPU temperature (PawnIO) and graphics card tuning need them, and so do stopping other programs’ services and keeping them from starting with Windows.',
  adminSetUp: 'Candela is set up to start with them; restart it to use them now.',
  adminWill: 'Restarting sets Candela up to start with Windows with administrator rights (Windows asks once), then starts it that way now.',
  restartAdmin: 'Restart with administrator rights',
  restartAdminShort: 'Restart as administrator',
  restartingAdmin: 'Waiting for Windows…',
  restartedAdmin: 'Candela restarts with administrator rights; this page reconnects by itself',
  tray: 'The tray settings',
  tooltip: 'Tooltip on the tray icon',
  tooltipShows: 'Shows these values when you point at the tray icon.',
  tooltipSaidOn: 'The tray icon’s tooltip shows the temperatures',
  tooltipSaidOff: 'The tray icon’s tooltip shows only Candela’s name',
  tooltipWhat: 'tooltip',
  values: 'Tooltip values',
  noValues: 'None',
  defaults: 'Default values',
  valuesSaid: 'The tooltip’s values are changed',
  now: 'Now',
  noReading: 'None of these values has a reading yet.',
  off: 'Off',
  asIcon: 'Value as the tray icon',
  asIconHelp: 'One value drawn as the tray icon itself, like HWiNFO’s tray icons. Off at first; while it’s on, the app asks for the value every 3 seconds.',
  asIconNone: 'None: Candela’s icon',
  asIconWaiting: 'No reading now: Candela’s own icon shows until there is one.',
  asIconSaid: 'The tray icon shows {name}',
  asIconSaidNone: 'The tray icon is Candela’s again',
  deps: 'Components',
  depsNone: 'Nothing to check on this system.',
  depsFine: 'All in place',
  depsOne: '{name}: {state}',
  depsMany: '{n} need attention',
  depsNoWay: 'What Candela can’t install itself on this PC has a download link on its row.',
  optional: 'Optional',
  adds: 'Adds {list}.',
  neededFor: 'Needed for {list}.',
  stateRunning: 'Running',
  stateSetUp: 'Set up',
  stateInstalled: 'Installed',
  stateNotSetUp: 'Not set up',
  stateNotInstalled: 'Not installed',
  stateOutdated: 'Update available',
  stateProblem: 'Needs attention',
  stateOptional: 'Optional',
  stateNotNeeded: 'Not needed',
  stateUnknown: 'Unknown',
  version: 'Version {v}',
  install: 'Install',
  update: 'Update',
  starting: 'Starting…',
  sensorSettings: 'Sensor settings',
  couldntInstall: 'Couldn’t install {name}: {why}',
  programs: 'Other lighting programs',
  programsRunning: {
    one: '{names} is running: it and Candela both send colours to the same devices, so the lights flicker or keep the other program’s setup. Stop it below.',
    other: '{names} are running: they and Candela both send colours to the same devices, so the lights flicker or keep the other program’s setup. Stop them below.',
  },
  programsNone: 'None running',
  programsNow: '{names} running',
  programsStopWindows: 'Stop ends the program and its background services (Windows may ask for administrator rights for those), then Candela looks for your devices again. Turn off Start with Windows to keep it from starting again at the next sign-in.',
  programsLinux: 'Stop ends the program, then Candela looks for your devices again. On Linux, Candela doesn’t change what starts these programs yet: turn that off in the program, or in your desktop’s startup settings.',
  programsStop: 'Stop ends the program, then Candela looks for your devices again.',
  running: 'Running',
  installedIdle: 'Installed, not running',
  installedOnly: 'Installed',
  notInstalled: 'Not installed',
  notRunning: 'Not running',
  uses: 'Uses {what}.',
  runningNow: 'Running now: ',
  stop: 'Stop',
  stopping: 'Stopping…',
  stopTitle: 'Stop {app}?',
  stopApp: 'Stop {app}',
  stopText: 'Candela ends {procs} and stops their background services. Windows may ask for administrator rights to stop services.',
  stopped: '{app} stopped; Candela looked for your devices again',
  withWindows2: 'Start with Windows',
  startsOn: 'Starts with Windows',
  startsOff: 'Kept from starting with Windows',
  startsNot: 'Doesn’t start with Windows',
  autostartNone: 'Candela found nothing that starts it with Windows.',
  autostartUnknown: 'Candela doesn’t know yet where this program starts from with Windows.',
  kindRunUser: 'Startup entry (this account)',
  kindRunMachine: 'Startup entry (all accounts)',
  kindRunMachine32: 'Startup entry (all accounts, 32-bit)',
  kindStartupUser: 'Startup folder (this account)',
  kindStartupAll: 'Startup folder (all accounts)',
  kindTask: 'Scheduled task',
  kindService: 'Service',
  kindPackaged: 'Store app',
  startAutomatic: 'Automatic',
  startAutomaticDelayed: 'Automatic (delayed)',
  startManual: 'Manual',
  startDisabled: 'Disabled',
  keptShared: 'Also used by {names}: left as it is.',
  keptStoreApp: 'A Store app: switch it off in Windows Settings → Apps → Startup.',
  keptBattery: 'Sets the battery charge limit at start: left on.',
  keptUnknownValue: 'Its Startup apps setting is one Candela doesn’t know: left as it is.',
  keptPolicy: 'Set by a policy: left as it is.',
  keptOtherAccount: 'Candela runs as another Windows account than the one signed in: left as it is.',
  keptDriver: 'Came with a driver from Windows: left as it is. You can switch it in Windows’ Services.',
  sharedPick: 'Also used by {names}: left as it is unless you turn it off too.',
  sharedPicked: 'Also used by {names}: turned off too, as you chose.',
  turnOffToo: 'Turn off too',
  pickTitle: 'Turn off {name} too?',
  pickText: 'Other programs ({names}) may use it too, and may not work as they should while it doesn’t start. Turning Start with Windows on again for {app} puts it back as it was.',
  pickSaid: '{name} no longer starts with Windows',
  pickShared: 'Also used by other programs. Tick those to turn off too:',
  keepStopped: 'Keep it stopped',
  keepStoppedTitle: 'Keep {app} stopped?',
  keepStoppedText: 'Candela ends {app} whenever it starts, the way Stop does: also when you open it yourself, until you turn this off. Services that need administrator rights are left running while Candela runs without them.',
  keepStoppedOn: 'Candela keeps {app} stopped',
  keepStoppedOff: 'Candela no longer stops {app}',
  byCandela: 'Turned off by Candela',
  needsAdminShort: 'Needs administrator rights',
  autostartAdmin: 'Candela runs without administrator rights, so it can’t change startup entries for all accounts, scheduled tasks or services. Restart it with administrator rights first.',
  offTitle: 'Keep {app} from starting with Windows?',
  offText: 'Candela turns these off the way Windows’ Startup apps and Services do, turns them off again if {app} turns them back on, and puts everything back as it was when you turn this on again.',
  offNothing: 'Nothing of {app} starts with Windows now. Candela keeps it that way if {app} adds a startup entry later, and puts everything back when you turn this on again.',
  servicesManual: 'Its services are set to Manual: they start only when something asks for them.',
  servicesDisabled: 'Its services are set to Disabled: they don’t start at all, even when the program asks.',
  leftAlone: 'Left as they are: {list}.',
  turnOff: 'Turn off',
  offSaid: '{app} no longer starts with Windows',
  onSaid: '{app} starts with Windows as before',
  servicesChoice: 'Its services',
  servicesSaidDisabled: 'Its services are Disabled',
  servicesSaidManual: 'Its services are Manual',
  farDeps: 'The drivers and programs Candela uses, and installing those missing.',
  farPrograms: 'Other lighting programs that send colours to the same devices.',
  couldnt: 'Couldn’t ask the service: {why}',
  on: 'On',
  yes: 'Yes',
  no: 'No',
  loading: 'Loading…',
  systemPage: 'Start-up, components and programs',
  gpuSwitch: 'Start without GPU values',
  gpuSwitchNamed: 'A file named',
  gpuSwitchFile: 'If graphics card values crash the PC at start: a file named no-gpu-apply stops them.',
  gpuSwitchHelp: 'Create an empty file named no-gpu-apply next to Candela’s settings file (%APPDATA%\\candela on Windows, ~/.config/candela on Linux), also from Windows’ Safe Mode, or start Candela with --no-gpu-apply. Candela then applies no graphics card values at start, neither Apply at start nor profiles’ presets, until the file is gone. The Performance page shows the exact place.',
});

/** @typedef {Parameters<typeof tr>[0]} Key */

/** How Candela can start with Windows: each choice's words. @type {Record<string, Key>} */
const MODES = { off: 'modeOff', user: 'modeUser', admin: 'modeAdmin' };

/** What starts a program with Windows, by `kind`. @type {Record<string, Key>} */
const KINDS = {
  run_user: 'kindRunUser',
  run_machine: 'kindRunMachine',
  run_machine_32: 'kindRunMachine32',
  startup_user: 'kindStartupUser',
  startup_all: 'kindStartupAll',
  task: 'kindTask',
  service: 'kindService',
  packaged: 'kindPackaged',
};

/** A service's start type, by `start`. @type {Record<string, Key>} */
const STARTS = { automatic: 'startAutomatic', automatic_delayed: 'startAutomaticDelayed', manual: 'startManual', disabled: 'startDisabled' };

/** Why an entry is left as it is, by `kept`. @type {Record<string, Key>} */
const KEPT = {
  shared: 'keptShared',
  store_app: 'keptStoreApp',
  battery: 'keptBattery',
  unknown_value: 'keptUnknownValue',
  policy: 'keptPolicy',
  other_account: 'keptOtherAccount',
  driver: 'keptDriver',
};

/** A dependency's state in a word, and its tone. @type {Record<string, (d: any) => [string, '' | 'ok' | 'warn']>} */
const STATE = {
  ok: (d) => [tr(d.kind === 'Program' ? 'stateRunning' : d.kind === 'Setup' ? 'stateSetUp' : 'stateInstalled'), 'ok'],
  missing: (d) => [tr(d.kind === 'Setup' ? 'stateNotSetUp' : 'stateNotInstalled'), d.optional ? '' : 'warn'],
  outdated: () => [tr('stateOutdated'), 'warn'],
  problem: (d) => [tr('stateProblem'), d.optional ? '' : 'warn'],
  not_needed: (d) => [tr(d.optional ? 'stateOptional' : 'stateNotNeeded'), ''],
  unknown: () => [tr('stateUnknown'), ''],
};

/** Most values the tooltip shows (the service's limit). */
const TRAY_MAX = 6;
const NEEDS_WORK = ['missing', 'outdated', 'problem'];

/** A name as part of an element id ("Armoury Crate" → "armoury-crate"). @param {string} s */
const slug = (s) => String(s).toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');

/** What this PC says about itself (this PC's only): asked on while something watches it live, and faster while something installs. */
export const system = new Source(() => api.get('/api/system'), {
  when: here,
  liveOnly: true,
  every: (s) => ((s?.dependencies || []).some((/** @type {any} */ d) => d.job?.state === 'running') ? 1500 : 4000),
  retry: 8000,
  seen: (s) => tellFinished(s),
});

/** The tray's settings, with its tooltip's lines now (they move: a sheet asks on), and the values there are. */
export const tray = new Source(async () => {
  const [t, c] = await Promise.all([api.get('/api/tray'), apiMaybe('/api/quick/sensors').catch(() => null)]);
  return { tray: t, choices: /** @type {any[]} */ (Array.isArray(c?.sensors) ? c.sensors : []) };
}, { liveOnly: true, every: () => 5000, retry: 5000 });

/** The job state each dependency had at the last look, to say once when an install ends. */
const jobs = new Map();

/** An install that ended since the last look: says how it went, once. @param {any} s */
function tellFinished(s) {
  for (const d of s?.dependencies || []) {
    const was = jobs.get(d.id);
    const now = d.job?.state || null;
    if (was === 'running' && now && now !== 'running') {
      toast(`${systemPart(d.name)}: ${systemSaid(d.job.message)}`, { kind: now === 'done' ? 'ok' : 'error', timeout: 9000 }); // i18n-ignore
      if (now === 'done') { refreshStatus(); loadDevices(true).catch(() => {}); }
    }
    jobs.set(d.id, now);
  }
}

/** Why /api/system or the tray didn't answer, in words; '' once it did or while it loads. @param {typeof system | typeof tray} source @param {string} what */
const failedText = (source, what) => {
  const why = source.failed.value;
  return why === 'missing' ? words('older', { what }) : why ? tr('couldnt', { why }) : '';
};

/** A value that says why there is none yet. @param {string} failed */
const waitingVal = (failed) => (here() ? val(failed || tr('loading'), { tone: failed ? 'bad' : '', dim: !failed }) : val(words('locked'), { dim: true }));

/* ─── Start-up ─── */

/** While Windows is asked: the rows wait. */
const autoBusy = signal(false);

/**
 * Changes how Candela starts with Windows; Windows may ask first.
 * @param {string} id  The row. @param {object} body @param {(v: any) => string} said
 * @param {() => unknown} [undo]
 */
async function setAutostart(id, body, said, undo) {
  autoBusy.value = true;
  await save(id, async () => {
    const v = await api.put('/api/system/autostart', body, { timeout: LONG_TIMEOUT });
    const s = system.peek();
    if (s) system.set({ ...s, autostart: v });
    return v;
  }, { done: said, undo });
  autoBusy.value = false;
  system.refresh();
}

/** @param {string} mode @param {string} before */
function setMode(mode, before) {
  setAutostart('autostart', { service: mode }, () => (mode === 'admin' && system.peek()?.admin === false ? tr('adminNext') : tr(mode === 'off' ? 'modeSaidOff' : 'modeSaidOn')),
    before && before !== mode ? () => setMode(before, '') : undefined);
}

/** @param {boolean} on @param {boolean} [undo] */
function setTrayIcon(on, undo = true) {
  setAutostart('tray-icon', { app: on }, () => (on ? tr('trayIconOn') : tr('trayIconOff')), undo ? () => setTrayIcon(!on, false) : undefined);
}

/** Starts Candela again with administrator rights; Windows asks. */
const adminButton = () => html`<cd-button small label=${tr('restartAdminShort')} full-label=${tr('restartAdmin')} busy-label=${tr('restartingAdmin')} ?disabled=${!here()}
  @click=${(/** @type {Event} */ e) => /** @type {any} */ (e.currentTarget).run(() => save('admin', askForAdmin, { done: tr('restartedAdmin') }))}></cd-button>`;

/** What is wrong with the start, under its row; null when nothing is. @param {any} a  `autostart` of /api/system. */
function autostartNotes(a) {
  if (!autoBusy.value && !a.task_disabled && !a.task_unreadable && !a.entry_disabled && !a.elsewhere) return null;
  const name = a.task_name || 'Candela';
  return html`
    ${autoBusy.value ? html`<p class="settings-muted" role="status">${tr('waiting')}</p>` : nothing}
    ${a.task_disabled ? html`<cd-note tone="warn" text=${tr('taskDisabled', { n: name })}></cd-note>` : nothing}
    ${a.task_unreadable ? html`<cd-note tone="warn" text=${tr('taskUnreadable', { n: name })}>${a.can_elevate
      ? html`<div class="settings-line"><cd-button small label=${tr('setUpAgain')} ?disabled=${autoBusy.value}
          @click=${() => setAutostart('autostart', { service: 'admin' }, () => tr('setUpAgainSaid'))}></cd-button></div>` : nothing}</cd-note>` : nothing}
    ${a.entry_disabled ? html`<cd-note tone="warn" text=${tr('entryDisabled')}></cd-note>` : nothing}
    ${a.elsewhere ? html`<cd-note tone="warn"><p>${tr('elsewhere').split('{path}')[0]}<code class="settings-code">${privateText(a.elsewhere)}</code>${tr('elsewhere').split('{path}')[1] ?? ''}</p></cd-note>` : nothing}`;
}

/** Whether the app (the window and the tray icon) is one this PC has. @param {any} a */
const hasApp = (a) => a?.app !== null && a?.app !== undefined;

/** Window at sign-in and the delay: `startup` of /api/settings. @param {any} a */
function startupRows(a) {
  if (!isObj(value(['startup']))) return nothing;
  return html`
    ${hasApp(a) ? switchRow({
      id: 'open-window', heading: tr('window'), help: tr('windowText'), path: ['startup', 'open_window'], said: (on) => tr(on ? 'windowSaidOn' : 'windowSaidOff'),
    }) : nothing}
    ${row({
      id: 'startup-delay', heading: tr('delay'), help: `${tr('delayWait')} ${tr('delayHelp')}`,
      content: html`<cd-number label=${tr('delay')} hide-label .value=${Number(value(['startup', 'delay_s']) ?? 0) || 0} min="0" max="120" step="1" unit="s" ?disabled=${!here()}
        @change=${(/** @type {Event} */ e) => {
          const v = Math.round(Number(/** @type {any} */ (e.currentTarget).value) || 0);
          setSetting('startup-delay', ['startup', 'delay_s'], v, { said: (/** @type {number} */ x) => (x ? tr('delaySaid', { s: x }) : tr('delaySaidNone')) });
        }}></cd-number>`,
    })}`;
}

/** The Start-up card's rows. */
export function startRows() {
  const s = system.value;
  if (!s) {
    const wait = waitingVal(failedText(system, tr('systemPage')));
    return html`${row({ id: 'autostart', heading: tr('withWindows'), content: wait })}
      ${row({ id: 'admin', heading: tr('admin'), help: tr('adminHelp'), content: here() ? nothing : wait })}
      ${startupRows(null)}`;
  }
  const a = isObj(s.autostart) ? s.autostart : {};
  if (!a.supported) {
    return row({
      id: 'autostart', heading: tr('startAtLogin'),
      help: s.platform === 'linux' ? `${tr('linuxText')} systemctl --user enable --now candela` : tr('windowsOnly'), // i18n-ignore
      content: s.platform === 'linux' ? val(a.linux_unit ? tr('on') : tr('off')) : val(tr('windowsOnly'), { dim: true }),
      aside: s.platform === 'linux' ? tr('linuxUnit') : '',
    });
  }
  const mode = a.service || 'off';
  const options = Object.entries(MODES).map(([v, label]) => ({
    value: v,
    label: v === 'admin' && a.can_elevate ? tr('recommended') : tr(label),
    disabled: v === 'admin' && !a.can_elevate && mode !== 'admin',
  }));
  const elevate = s.admin !== true && a.can_elevate;
  return html`
    ${row({
      id: 'autostart', heading: tr('withWindows'),
      help: [`${tr('modeUser')}: ${tr('modeUserText')}`, `${tr('modeAdmin')}: ${tr('modeAdminText')}`, a.can_elevate ? '' : tr('notAdminAccount')].filter(Boolean).join(' '),
      aside: mode === 'admin' && !a.can_elevate ? tr('needsAdminAccount') : '', tone: 'warn',
      content: html`<cd-select class="grow" label=${tr('withWindows')} hide-label settle="-1" .options=${options} .value=${mode} ?disabled=${autoBusy.value || !here()}
        @change=${(/** @type {Event} */ e) => setMode(String(/** @type {any} */ (e.currentTarget).value), mode)}></cd-select>`,
      below: autostartNotes(a),
    })}
    ${row({
      id: 'admin', heading: tr('admin'), help: [tr('adminHelp'), elevate ? tr(mode === 'admin' ? 'adminSetUp' : 'adminWill') : ''].filter(Boolean).join(' '),
      content: html`${val(s.admin === true ? tr('yes') : tr('no'))}${elevate ? adminButton() : nothing}`,
    })}
    ${startupRows(a)}`;
}

/** The start switch of GPU values (a file or an option), in words: nothing to change here. */
export const gpuSwitchRow = () => row({
  id: 'gpu-start-switch', heading: tr('gpuSwitch'), anywhere: true, help: `${tr('gpuSwitchFile')} ${tr('gpuSwitchHelp')}`,
  content: html`${val(tr('gpuSwitchNamed'))}${codeOf('no-gpu-apply')}`,
});

/* ─── The tray icon ─── */

/**
 * @param {string} id  The row. @param {Record<string, unknown>} patch
 * @param {string} said @param {Record<string, unknown> | null} [back]  What Undo sends.
 */
async function setTray(id, patch, said, back = null) {
  await save(id, async () => {
    tray.set({ tray: await api.put('/api/tray', patch), choices: tray.peek()?.choices ?? [] });
  }, { done: said, undo: back ? () => setTray(id, back, said, null) : undefined });
}

/** What the tooltip shows: the values chosen, else the defaults. @param {any} t */
function trayNames(t) {
  const custom = Array.isArray(t?.sensors) && t.sensors.length > 0;
  return { custom, names: /** @type {string[]} */ (custom ? t.sensors : Array.isArray(t?.defaults) ? t.defaults : []) };
}

/** Whether this PC has the tray icon: Candela's app on Windows; until the system is known, as if. */
export const trayHere = () => (system.value?.platform ?? 'windows') === 'windows';

/** The Tray card's rows. */
export function trayRows() {
  const s = system.value;
  const a = isObj(s?.autostart) ? s.autostart : null;
  const iconOn = typeof s?.tray_icon === 'boolean' ? s.tray_icon : !!a?.app;
  const icon = a?.supported === false || (a && !hasApp(a)) ? nothing : row({
    id: 'tray-icon', heading: tr('trayIcon'),
    help: [iconOn && a?.app_disabled ? tr('appDisabled') : '', tr('trayIconText'), tr('trayIconHelp')].filter(Boolean).join(' '),
    aside: iconOn && a?.app_disabled ? tr('appDisabledShort') : '', tone: 'warn',
    content: a ? html`<cd-switch label=${tr('trayIcon')} hide-label .checked=${iconOn} ?disabled=${autoBusy.value || !here()}
      @change=${(/** @type {Event} */ e) => setTrayIcon(/** @type {HTMLInputElement} */ (e.currentTarget).checked)}></cd-switch>`
      : waitingVal(failedText(system, tr('systemPage'))),
  });
  const t = tray.value?.tray;
  if (!t) {
    const failed = failedText(tray, tr('tray'));
    return html`${icon}${row({ id: 'tray-temps', heading: tr('tooltip'), anywhere: true, content: val(failed || tr('loading'), { tone: failed ? 'bad' : '', dim: !failed }) })}`;
  }
  const choices = tray.value?.choices ?? [];
  const off = !here();
  const { names } = trayNames(t);
  const iconOptions = [
    { value: '', label: tr('asIconNone') },
    ...(t.icon && !choices.some((c) => c?.name === t.icon) ? [{ value: t.icon, label: choiceLabel(choices, t.icon) }] : []),
    ...valueOptions(choices),
  ];
  const v = t.icon_value;
  return html`${icon}
    ${row({
      id: 'tray-icon-value', heading: tr('asIcon'), help: tr('asIconHelp'), aside: v && !v.text ? tr('asIconWaiting') : '',
      content: html`<cd-select class="grow" label=${tr('asIcon')} hide-label settle="-1" .options=${iconOptions} .value=${t.icon || ''} ?disabled=${off}
        @change=${(/** @type {Event} */ e) => {
          const name = String(/** @type {any} */ (e.currentTarget).value || '');
          setTray('tray-icon-value', { icon: name || null }, name ? tr('asIconSaid', { name: choiceLabel(choices, name) }) : tr('asIconSaidNone'), { icon: t.icon || null });
        }}></cd-select>`,
    })}
    ${row({
      id: 'tray-temps', heading: tr('tooltip'), help: tr('tooltipShows'),
      content: html`<cd-switch label=${tr('tooltip')} hide-label .checked=${!!t.tooltip} ?disabled=${off}
        @change=${(/** @type {Event} */ e) => {
          const on = /** @type {HTMLInputElement} */ (e.currentTarget).checked;
          setTray('tray-temps', { tooltip: on }, tr(on ? 'tooltipSaidOn' : 'tooltipSaidOff'), { tooltip: !on });
        }}></cd-switch>`,
    })}
    ${row({
      id: 'tray-values', heading: tr('values'), content: opener('#/settings/general/tray-values', tr('values'),
        names.map((n) => choiceLabel(choices, n)).join(', ') || tr('noValues')),
    })}`;
}

/** The sheet of the tooltip's values: which, and what it shows now. */
export function traySheet() {
  const t = tray.value?.tray;
  if (!t) return html`<p class="settings-muted" role="status">${failedText(tray, tr('tray')) || tr('loading')}</p>`;
  const { custom, names } = trayNames(t);
  const lines = Array.isArray(t.lines) ? t.lines : [];
  const off = !here();
  return html`${valuePicker({
    names, choices: tray.value?.choices ?? [], max: TRAY_MAX, what: tr('tooltipWhat'), disabled: off,
    onChange: (list) => setTray('tray-values', { sensors: list }, tr('valuesSaid'), { sensors: custom ? names : [] }),
  })}
  ${custom ? html`<div><cd-button small ghost label=${tr('defaults')} ?disabled=${off}
    @click=${() => setTray('tray-values', { sensors: [] }, tr('valuesSaid'), { sensors: names })}></cd-button></div>` : nothing}
  <h3 class="st-sub">${tr('now')}</h3>
  ${lines.length ? html`<p class="st-tip">${lines.map((/** @type {string} */ l) => html`<span>${l}</span>`)}</p>` : html`<p class="settings-muted">${t.tooltip ? tr('noReading') : tr('off')}</p>`}`;
}

/* ─── Components: the drivers and programs Candela uses ─── */

/** @param {any} d @param {Event} e */
async function install(d, e) {
  // The element the listener is on (the click's target is the button inside it);
  // read now, as the event forgets it once its dispatch ends.
  const button = /** @type {any} */ (e.currentTarget);
  const dialog = installDialog(d);
  const ok = await confirmDialog({ heading: dialog.title, message: dialog.message, confirm: dialog.confirm, danger: false });
  if (!ok) return;
  await button.run(async () => {
    try {
      const r = await api.post('/api/system/install', { id: d.id }, { timeout: LONG_TIMEOUT });
      jobs.set(d.id, r?.job?.state || 'running');
      toast(startedText(d), { kind: 'info', timeout: 6000 });
    } catch (err) {
      toast(tr('couldntInstall', { name: d.name, why: (err).message }), { kind: 'error' });
    }
    await system.refresh();
  });
}

/** @param {any} d */
function depRow(d) {
  const running = d.job?.state === 'running';
  const [stateLabel, tone] = (STATE[d.state] || (() => [humanize(d.state || 'unknown'), '']))(d);
  const needsWork = NEEDS_WORK.includes(d.state);
  const canElevate = system.value.admin === false && system.value.autostart?.can_elevate;
  const chips = [d.kind && systemPart(d.kind), d.version ? tr('version', { v: d.version }) : null].filter(Boolean);
  return settingRow({
    id: `dep-${slug(d.id)}`,
    heading: systemPart(d.name),
    description: html`<span class="settings-lines">
      <span class="settings-line">${running ? html`<cd-badge tone="warn">${jobBadge(d.job)}</cd-badge>` : html`<cd-badge tone=${tone}>${d.label ? systemPart(d.label) : stateLabel}</cd-badge>`}${chips.map((c) => html`<cd-badge>${c}</cd-badge>`)}</span>
      ${d.needed_for?.length ? html`<span>${tr(d.optional ? 'adds' : 'neededFor', { list: formatList(d.needed_for.map(systemPart)) })}</span>` : nothing}
      ${d.detail ? html`<span>${privateText(systemSaid(d.detail))}</span>` : nothing}
      ${d.fix && !running && needsWork ? html`<span class="settings-fix">${systemSaid(d.fix)}</span>` : nothing}</span>`,
    content: html`
      ${d.install && !running && needsWork ? html`<cd-button small ?primary=${!d.optional} icon="download" label=${d.install.update ? tr('update') : tr('install')}
        busy-label=${tr('starting')} @click=${(/** @type {Event} */ e) => install(d, e)}></cd-button>` : nothing}
      ${d.actions?.includes('admin') && canElevate ? adminButton() : nothing}
      ${d.actions?.includes('sensors') && d.state !== 'ok' && !(d.optional && d.state === 'not_needed')
        ? html`<cd-button small label=${tr('sensorSettings')} href="#/settings/pc/sensor-sources"></cd-button>` : nothing}
      ${d.state !== 'ok' ? (d.links || []).map((/** @type {any} */ l) => outsideLink(l.url, systemPart(l.label))) : nothing}`,
    below: installJob(d),
  });
}

/** Whether everything Candela needs is there, in a word or two, and its tone. @returns {[string, '' | 'ok' | 'warn' | 'bad']} */
function depsState() {
  const s = system.value;
  if (!s) {
    const failed = failedText(system, tr('systemPage'));
    return [here() ? failed || tr('loading') : words('locked'), failed ? 'bad' : ''];
  }
  const bad = (s.dependencies || []).filter((/** @type {any} */ d) => !d.optional && NEEDS_WORK.includes(d.state));
  if (!bad.length) return [tr('depsFine'), 'ok'];
  return [bad.length === 1 ? tr('depsOne', { name: systemPart(bad[0].name), state: bad[0].label ? systemPart(bad[0].label) : STATE[bad[0].state](bad[0])[0] }) : tr('depsMany', { n: bad.length }), 'warn'];
}

/** The rows that open the two sheets: Components, and Other lighting programs. */
export function needsRows() {
  const s = system.value;
  const [text, tone] = depsState();
  const running = (s?.programs || []).filter((/** @type {any} */ p) => p.running).map((/** @type {any} */ p) => p.app);
  return html`${row({ id: 'dependencies', heading: tr('deps'), help: tr('farDeps'), content: opener('#/settings/pc/dependencies', tr('deps'), text, { tone }) })}
    ${row({
      id: 'programs', heading: tr('programs'), help: tr('farPrograms'),
      content: !s ? opener('#/settings/pc/programs', tr('programs'), text) : opener('#/settings/pc/programs', tr('programs'),
        running.length ? tr('programsNow', { names: formatList(running) }) : tr('programsNone'), { tone: running.length ? 'warn' : '' }),
    })}`;
}

/** What a sheet of /api/system says without an answer. @param {string} far */
const noSystem = (far) => (!here() ? html`<p class="settings-muted">${far}</p><p class="settings-muted">${words('locked')}</p>`
  : system.failed.value === 'missing' ? olderNote(tr('systemPage'))
    : system.failed.value ? html`<cd-note tone="bad" text=${tr('couldnt', { why: system.failed.value })}></cd-note>`
      : html`<p class="settings-muted" role="status">${tr('loading')}</p>`);

/** The Components sheet: a row each, those Candela needs first. */
export function componentsSheet() {
  const s = system.value;
  if (!s) return noSystem(tr('farDeps'));
  const deps = Array.isArray(s.dependencies) ? s.dependencies : [];
  const optional = deps.filter((/** @type {any} */ d) => d.optional);
  const noWay = deps.some((/** @type {any} */ d) => !d.install && ['missing', 'outdated'].includes(d.state) && ['pawnio', 'webview2'].includes(d.id));
  if (!deps.length) return html`<p class="settings-muted">${tr('depsNone')}</p>`;
  return html`${noWay ? html`<cd-note text=${tr('depsNoWay')}></cd-note>` : nothing}
    <div class="st-rows">${deps.filter((/** @type {any} */ d) => !d.optional).map(depRow)}</div>
    ${optional.length ? html`<h3 class="st-sub">${tr('optional')}</h3><div class="st-rows">${optional.map(depRow)}</div>` : nothing}`;
}

/* ─── Other lighting programs ─── */

/** @param {any} p @param {Event} e */
async function stop(p, e) {
  const button = /** @type {any} */ (e.currentTarget);
  const ok = await confirmDialog({ heading: tr('stopTitle', { app: p.app }), message: tr('stopText', { procs: (p.processes || []).join(', ') }), confirm: tr('stopApp', { app: p.app }), danger: false });
  if (!ok) return;
  await button.run(async () => {
    try {
      const r = await api.post('/api/conflicts/stop', { app: p.app, processes: p.processes });
      const failed = Array.isArray(r?.failed) ? r.failed : [];
      if (failed.length) toast(`${p.app}: ${failed.map((/** @type {any} */ f) => systemSaid(String(f))).join('; ')}`, { kind: 'warn', timeout: 9000 }); // i18n-ignore
      else toast(tr('stopped', { app: p.app }), { kind: 'ok' });
      refreshStatus();
      loadDevices(true).catch(() => {});
    } catch (err) {
      toast(`${p.app}: ${/** @type {Error} */ (err).message}`, { kind: 'error' }); // i18n-ignore
    }
    await system.refresh();
  });
}

/**
 * Turns a program's start with Windows off (after the user saw its entries) or
 * back on. @param {any} p @param {boolean} on @param {string} [services]
 * @param {HTMLInputElement} [toggle]  The switch, set back to what is true afterwards.
 */
async function autostartSet(p, on, services, toggle) {
  const a = p.autostart || {};
  const entries = Array.isArray(a.entries) ? a.entries : [];
  const switchable = entries.filter((/** @type {any} */ e) => e.switchable);
  // Shared parts the user may tick to turn off too: none by default.
  const optional = entries.filter((/** @type {any} */ e) => e.opt_in && !e.included);
  /** @type {Set<string>} */
  const picked = new Set();
  if (!on && !services) {
    const kept = entries.filter((/** @type {any} */ e) => !e.switchable && !e.opt_in);
    const choice = a.services === 'disabled' ? tr('servicesDisabled') : tr('servicesManual');
    const ok = await confirmDialog({
      heading: tr('offTitle', { app: p.app }),
      message: switchable.length ? tr('offText', { app: p.app }) : tr('offNothing', { app: p.app }),
      details: html`
        ${switchable.length ? html`<ul class="settings-list">${switchable.map((/** @type {any} */ e) => html`<li>${entryText(e)}</li>`)}</ul>` : nothing}
        ${a.has_services ? html`<p class="dlg-text">${choice}</p>` : nothing}
        ${a.warning ? html`<p class="dlg-text">${systemSaid(a.warning)}</p>` : nothing}
        ${a.admin_needed ? html`<p class="dlg-text">${tr('autostartAdmin')}</p>` : nothing}
        ${kept.length ? html`<p class="dlg-text">${tr('leftAlone', { list: kept.map((/** @type {any} */ e) => e.label || e.name).join(', ') })}</p>` : nothing}
        ${optional.length ? html`<p class="dlg-text">${tr('pickShared')}</p><ul class="settings-list">${optional.map((/** @type {any} */ e) => html`<li><label class="settings-line">
          <input type="checkbox" @change=${(/** @type {Event} */ ev) => { if (/** @type {HTMLInputElement} */ (ev.currentTarget).checked) picked.add(e.id); else picked.delete(e.id); }}>
          <span>${entryText(e)}</span></label></li>`)}</ul>` : nothing}`,
      confirm: tr('turnOff'),
      danger: false,
    });
    if (!ok) { if (toggle) toggle.checked = true; return; }
  }
  const body = on ? { app: p.app, start_with_windows: true }
    : { app: p.app, start_with_windows: false, entries: [...switchable.map((/** @type {any} */ e) => e.id), ...picked], ...(services ? { services } : {}) };
  await save(`program-${slug(p.app)}`, async () => {
    const r = await api.post('/api/conflicts/autostart', body, { timeout: LONG_TIMEOUT });
    const failed = Array.isArray(r?.failed) ? r.failed : [];
    if (failed.length) toast(`${p.app}: ${failed.map((/** @type {any} */ f) => systemSaid(String(f))).join('; ')}`, { kind: 'warn', timeout: 12000 }); // i18n-ignore
    return r;
  }, {
    // Something failed: the warning above says what, and no "done" says otherwise.
    done: (/** @type {any} */ r) => (Array.isArray(r?.failed) && r.failed.length ? ''
      : services ? tr(services === 'disabled' ? 'servicesSaidDisabled' : 'servicesSaidManual') : on ? tr('onSaid', { app: p.app }) : tr('offSaid', { app: p.app })),
  });
  await system.refresh();
  const now = (system.value?.programs || []).find((/** @type {any} */ x) => x.app === p.app);
  if (toggle && now?.autostart) toggle.checked = !now.autostart.keep_off;
}

/**
 * Turns one shared part off too, while the program is kept from starting
 * with Windows. @param {any} p @param {any} e
 */
async function pickShared(p, e) {
  const a = p.autostart || {};
  const ok = await confirmDialog({
    heading: tr('pickTitle', { name: e.label || e.name }),
    message: tr('pickText', { names: formatList((e.with || []).map(systemPart)), app: p.app }),
    confirm: tr('turnOff'),
    danger: false,
  });
  if (!ok) return;
  const entries = (a.entries || []).filter((/** @type {any} */ x) => x.switchable).map((/** @type {any} */ x) => x.id);
  await save(`program-${slug(p.app)}`, async () => {
    const r = await api.post('/api/conflicts/autostart', { app: p.app, start_with_windows: false, entries: [...entries, e.id] }, { timeout: LONG_TIMEOUT });
    const failed = Array.isArray(r?.failed) ? r.failed : [];
    if (failed.length) toast(`${p.app}: ${failed.map((/** @type {any} */ f) => systemSaid(String(f))).join('; ')}`, { kind: 'warn', timeout: 12000 }); // i18n-ignore
    return r;
  }, { done: () => tr('pickSaid', { name: e.label || e.name }) });
  await system.refresh();
}

/**
 * "Keep it stopped" on or off. @param {any} p @param {boolean} on
 * @param {HTMLInputElement} toggle  The switch, set back to what is true afterwards.
 */
async function keepStoppedSet(p, on, toggle) {
  if (on) {
    const ok = await confirmDialog({
      heading: tr('keepStoppedTitle', { app: p.app }),
      message: tr('keepStoppedText', { app: p.app }),
      confirm: tr('keepStopped'),
      danger: false,
    });
    if (!ok) { toggle.checked = false; return; }
  }
  await save(`program-${slug(p.app)}`, () => api.post('/api/conflicts/keep-stopped', { app: p.app, keep_stopped: on }),
    { done: () => tr(on ? 'keepStoppedOn' : 'keepStoppedOff', { app: p.app }) });
  await system.refresh();
  const now = (system.value?.programs || []).find((/** @type {any} */ x) => x.app === p.app);
  toggle.checked = !!now?.keep_stopped?.on;
}

/** The program's Keep it stopped switch (services that report it; not for a program whose processes Candela can't tell). @param {any} p */
function keepStoppedSwitch(p) {
  const k = p.keep_stopped;
  if (!k || (!k.on && ((!p.running && !p.installed) || p.running_known === false))) return nothing;
  return html`<cd-switch label=${tr('keepStopped')} text=${tr('keepStopped')} .checked=${!!k.on}
    @change=${(/** @type {Event} */ e) => {
      const toggle = /** @type {HTMLInputElement} */ (e.currentTarget);
      keepStoppedSet(p, toggle.checked, toggle);
    }}></cd-switch>`;
}

/** An entry in a line: what it is, its name and what it starts. @param {any} e */
function entryText(e) {
  return html`${KINDS[e.kind] ? tr(KINDS[e.kind]) : e.kind}: <code class="settings-code">${e.label || e.name}</code>${e.command && e.command !== e.name
    ? html` (<code class="settings-code">${privateText(e.command)}</code>)` : nothing}`;
}

/** A program's entries, what is kept, and the services' choice. @param {any} p */
function autostartBelow(p) {
  const a = p.autostart;
  const k = p.keep_stopped;
  const stopNote = k?.note?.text ? html`<cd-note tone=${k.gave_up ? 'warn' : 'info'} text=${systemSaid(k.note.text)}></cd-note>` : nothing;
  if (!a?.supported) return k?.note?.text ? html`<div class="settings-lines">${stopNote}</div>` : nothing;
  const entries = Array.isArray(a.entries) ? a.entries : [];
  if (!entries.length && !a.keep_off && !k?.note?.text) return nothing;
  return html`<div class="settings-lines">
    ${stopNote}
    ${a.note?.text ? html`<cd-note tone="info" text=${systemSaid(a.note.text)}></cd-note>` : nothing}
    ${a.admin_needed ? html`<cd-note tone="warn" text=${tr('autostartAdmin')}>${system.value?.autostart?.can_elevate
      ? html`<div class="settings-line">${adminButton()}</div>` : nothing}</cd-note>` : nothing}
    ${entries.length ? html`<ul class="settings-list">${entries.map((/** @type {any} */ e) => html`<li><span class="settings-lines">
      <span class="settings-line"><cd-badge tone=${e.on && e.switchable && a.keep_off ? 'warn' : ''}>${e.start ? (STARTS[e.start] ? tr(STARTS[e.start]) : e.start) : e.on ? tr('on') : tr('off')}</cd-badge>
        ${e.by_candela ? html`<cd-badge>${tr('byCandela')}</cd-badge>` : nothing}
        ${e.switchable && e.needs_admin && system.value?.admin === false ? html`<cd-badge>${tr('needsAdminShort')}</cd-badge>` : nothing}</span>
      <span>${entryText(e)}</span>
      ${e.opt_in ? html`<span class="settings-muted">${tr(e.included ? 'sharedPicked' : 'sharedPick', { names: formatList((e.with || []).map(systemPart)) })}</span>`
        : e.kept ? html`<span class="settings-muted">${KEPT[e.kept] ? tr(KEPT[e.kept], { names: formatList((e.with || []).map(systemPart)) }) : ''}</span>` : nothing}
      ${e.opt_in && !e.included && a.keep_off && e.on && !(e.needs_admin && system.value?.admin === false) ? html`<span class="settings-line"><cd-button small label=${tr('turnOffToo')}
        @click=${() => pickShared(p, e)}></cd-button></span>` : nothing}</span></li>`)}</ul>` : nothing}
    ${a.keep_off && a.has_services ? html`<span class="settings-line">${tr('servicesChoice')}
      <cd-select label=${tr('servicesChoice')} hide-label .options=${[{ value: 'manual', label: tr('startManual') }, { value: 'disabled', label: tr('startDisabled') }]} .value=${a.services || 'manual'}
        @change=${(/** @type {Event} */ e) => autostartSet(p, false, String(/** @type {any} */ (e.currentTarget).value))}></cd-select></span>` : nothing}
  </div>`;
}

/** The program's Start with Windows switch (Windows, where Candela knows its entries). @param {any} p */
function autostartSwitch(p) {
  const a = p.autostart;
  if (!a?.supported || (!a.keep_off && !(a.entries || []).length)) return nothing;
  const on = !a.keep_off;
  return html`<cd-switch label=${tr('withWindows2')} text=${tr('withWindows2')} .checked=${on}
    @change=${(/** @type {Event} */ e) => {
      const toggle = /** @type {HTMLInputElement} */ (e.currentTarget);
      autostartSet(p, toggle.checked, undefined, toggle);
    }}></cd-switch>`;
}

/** @param {any} p */
function programRow(p) {
  const badge = p.running ? html`<cd-badge tone="warn">${tr('running')}</cd-badge>`
    : p.installed ? html`<cd-badge>${tr(p.running_known === false ? 'installedOnly' : 'installedIdle')}</cd-badge>`
    : html`<cd-badge>${p.installed_known ? tr('notInstalled') : tr('notRunning')}</cd-badge>`;
  return settingRow({
    id: `program-${slug(p.app)}`,
    heading: p.app,
    description: html`<span class="settings-lines">
      <span class="settings-line">${badge}${p.installed?.version ? html`<cd-badge>${tr('version', { v: p.installed.version })}</cd-badge>` : nothing}</span>
      <span>${tr('uses', { what: systemPart(p.devices) })}</span>
      ${p.running && p.processes?.length ? html`<span>${tr('runningNow')}${p.processes.map((/** @type {string} */ x, /** @type {number} */ i) => html`${i ? ', ' : ''}<code class="settings-code">${x}</code>`)}</span>` : nothing}
      ${autostartLine(p)}</span>`,
    content: html`${autostartSwitch(p)}${keepStoppedSwitch(p)}${p.running ? html`<cd-button small label=${tr('stop')} busy-label=${tr('stopping')} @click=${(/** @type {Event} */ e) => stop(p, e)}></cd-button>` : nothing}`,
    below: autostartBelow(p),
  });
}

/** Whether it starts with Windows, in a line (Windows). @param {any} p */
function autostartLine(p) {
  const a = p.autostart;
  if (!a?.supported) return nothing;
  const entries = Array.isArray(a.entries) ? a.entries : [];
  if (a.keep_off) return html`<span class="settings-line"><cd-badge tone="ok">${tr('startsOff')}</cd-badge></span>`;
  if (!entries.length) return (p.installed || p.running) ? html`<span class="settings-muted">${a.known ? tr('autostartNone') : tr('autostartUnknown')}</span>` : nothing;
  return html`<span class="settings-line"><cd-badge tone=${a.on ? 'warn' : ''}>${a.on ? tr('startsOn') : tr('startsNot')}</cd-badge></span>`;
}

/** The sheet of other lighting programs: a row each. */
export function programsSheet() {
  const s = system.value;
  if (!s) return noSystem(tr('farPrograms'));
  const list = Array.isArray(s.programs) ? s.programs : [];
  const running = list.filter((/** @type {any} */ p) => p.running);
  return html`${running.length ? html`<cd-note tone="warn" text=${tr('programsRunning', { n: running.length, names: formatList(running.map((/** @type {any} */ p) => p.app)) })}></cd-note>` : nothing}
    <div class="st-rows">${list.map(programRow)}</div>
    <p class="settings-muted">${s.platform === 'windows' ? tr('programsStopWindows') : s.platform === 'linux' ? tr('programsLinux') : tr('programsStop')}</p>`;
}
