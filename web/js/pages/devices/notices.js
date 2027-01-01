// The notes above the Devices page's list: other lighting programs that fight
// Candela, administrator rights, hardware whose module is off,
// experimental drivers, no module at all, PawnIO, and the X870E Extreme's LCD
// panel in update mode or updating its firmware. Built with h(); the page
// mounts them once, and they follow the status.
//
// The two "Found …" notes can be put away: "Dismiss" keeps the devices they name
// at that moment in this browser (lib/devices.js, foundKey), and a
// device found later brings the note back with that one alone. Modules lists
// them all the same, with the way to turn each on.

import { enc } from '../../lib/util.js';
import { foundKey, putAway, stillNamed } from '../../lib/devices.js';
import { messages } from '../../lib/i18n.js';
import { api, apiMaybe, btn, busy, fill, h, icon, loadDevices, loadLayout, LONG_TIMEOUT, on, reportError, storage, store, tabbables, toast } from '../../core.js';
import { confirmDialog, note } from '../../ui.js';
import { onThisPc, refreshStatus } from '../../shell.js';
import { pawnioNotice } from '../../pawnio.js';
import { panelFirmwareNotice } from '../screens.js';
import { askForAdmin, canElevate, notAdminText } from '../../admin.js';

const t = messages('devices.notices', {
  dontShow: 'Don’t show again',
  noModules: 'No hardware modules are on',
  noModulesText: 'Each kind of hardware Candela drives is a module. Turn on the ones for your devices, or search for a device there to see whether Candela supports it.',
  openModules: 'Open Modules',
  conflicts: 'Other lighting programs are running and will fight Candela over your devices:',
  stop: 'Stop',
  stopTitle: 'End {app} and stop its background services',
  keepOff: 'Stop and keep off',
  keepOffTitle: 'End {app} and keep it from starting with Windows',
  conflictsWindows: 'Stop ends the program and its background services (Windows may ask for administrator rights for those), then Candela looks for your devices again. Stop and keep off also keeps it from starting with Windows, until you turn that on again in Settings › This PC. Devices they touched may need their power cut once before they behave. ',
  conflictsOther: 'Stop ends the program, then Candela looks for your devices again. Devices it touched may need their power cut once before they behave. ',
  settingsSystem: 'Settings › This PC',
  listsEvery: ' lists every program Candela watches for.',
  runAdmin: 'Run with administrator rights',
  noAdmin: 'Candela runs without administrator rights. RAM lighting, motherboard fans, the CPU temperature and graphics card tuning need them. ',
  noAdminText: 'Run with administrator rights sets Candela up to start with Windows that way, in the background with its tray icon (Windows asks you once), and restarts it now. ',
  startSettings: 'Start-with-Windows settings',
  stopAsk: 'Stop {app}?',
  stopText: 'Candela ends {processes} and stops their background services. Windows may ask for administrator rights to stop services.',
  stopApp: 'Stop {app}',
  failed: '{app}: {failed}',
  stopped: '{app} stopped; Candela looked for your devices again',
  stopFailed: 'Couldn\'t stop {app}',
  stopping: 'Stopping…',
  'kind.run_user': 'Startup entry (this account)',
  'kind.run_machine': 'Startup entry (all accounts)',
  'kind.run_machine_32': 'Startup entry (all accounts, 32-bit)',
  'kind.startup_user': 'Startup folder (this account)',
  'kind.startup_all': 'Startup folder (all accounts)',
  'kind.task': 'Scheduled task',
  'kind.service': 'Service',
  'kind.packaged': 'Store app',
  entry: '{kind}: ',
  autostartFailed: 'Couldn\'t look at what starts {app}',
  onlyWindows: 'Candela keeps programs from starting only on Windows',
  keepOffAsk: 'Stop {app} and keep it off?',
  keepOffText: 'Candela ends {processes} and stops their background services, then keeps {app} from starting with Windows by turning these off:',
  keepOffNothing: 'Candela ends {processes} and stops their background services, then keeps {app} from starting with Windows: nothing starts it now, and Candela turns off what it adds later.',
  manual: 'Its services are set to Manual: they start only when something asks for them.',
  adminNeeded: 'Candela runs without administrator rights, so it can’t change startup entries for all accounts, scheduled tasks or services. Restart it with administrator rights first.',
  left: 'Left as they are: {names}.',
  putBack: 'Turning Start with Windows on again in Settings › This PC puts everything back as it was.',
  alsoKeepStopped: 'Keep it stopped: Candela also ends {app} whenever it starts again, until you turn this off in Settings › This PC.',
  keptOff: '{app} stopped and no longer starts with Windows',
  restarts: 'Candela restarts with administrator rights; this page reconnects by itself',
  restartFailed: 'Couldn\'t restart with administrator rights',
  waiting: 'Waiting for Windows…',
  turnOnModule: 'Turn on {name}',
  isOn: '{name} is on',
  moduleFailed: 'Couldn\'t turn on {name}',
  turningOn: 'Turning on…',
  missing: { one: 'Found {n} device whose module is off: ', other: 'Found {n} devices whose module is off: ' },
  modules: 'Modules',
  dismiss: 'Dismiss',
  turnOn: 'Turn on experimental drivers',
  turnedOn: 'Experimental drivers are on',
  turnOnFailed: 'Couldn\'t turn on experimental drivers',
  experimental: { one: 'Found {n} device whose drivers are still experimental: ', other: 'Found {n} devices whose drivers are still experimental: ' },
  experimentalText: 'These drivers haven’t been tested on real hardware yet, so Candela only opens them with experimental drivers turned on (Modules). If a device then acts oddly, turn it off in Candela or cut its power once. RAM and graphics card lighting need the same switch.',
});

/** Where this browser keeps the devices the "Found …" notes no longer name. */
const FOUND_HIDDEN = 'devices.foundHidden';

/** The notes, in `root`, until `signal` ends. @param {HTMLElement} root @param {AbortSignal} signal */
export function mountNotices(root, signal) {
  const here = onThisPc();
  const conflictBox = h('div', { hidden: true });
  const expBox = h('div', { hidden: true });
  const modBox = h('div', { hidden: true });
  const noModBox = h('div', { hidden: true });
  root.append(pawnioNotice(signal), panelFirmwareNotice(signal), noModBox, conflictBox, modBox, expBox);
  const experimentalFound = () => (Array.isArray(store.status?.experimental_found) ? store.status.experimental_found : []);
  // No hardware module on: Candela looks for nothing, so say where to start.
  // "Dismiss" is this browser's choice (localStorage): a hint, not a setting.
  // A device of one of Candela's own drivers is there because its module is on, and
  // the list of modules is long: it is only asked for without one.
  const ownDevices = () => loadDevices().then((all) => all.some((/** @type {any} */ d) => d?.source === 'hid' || d?.source === 'smbus'), () => false);
  if (!storage.get('devices.noModulesHidden', false)) {
    ownDevices().then((own) => (own || signal.aborted ? null : apiMaybe('/api/modules'))).then((r) => {
      const list = Array.isArray(r?.modules) ? r.modules : null;
      if (!list || signal.aborted || list.some((m) => m.installed && m.kind !== 'tool' && m.kind !== 'mic_effect')) return;
      const hide = btn(t('dontShow'), () => { storage.set('devices.noModulesHidden', true); noModBox.hidden = true; }, { sm: true, ghost: true });
      fill(noModBox, h('div', { class: 'no-mod' },
        h('span', { class: 'mod-glyph', 'aria-hidden': 'true' }, icon('modules')),
        h('div', { class: 'no-mod-text' },
          h('strong', {}, t('noModules')),
          h('p', { class: 'help' }, t('noModulesText'))),
        h('div', { class: 'inline wrap' }, h('a', { class: 'btn sm primary', href: '#/modules' }, h('span', {}, t('openModules'))), hide)));
      noModBox.hidden = false;
    }).catch(() => {});
  }
  // Other lighting programs that are running and fight over the devices.
  function renderConflicts() {
    const list = Array.isArray(store.status?.conflicts) ? store.status.conflicts : [];
    const admin = store.status?.admin;
    const key = JSON.stringify([list, admin, canElevate()]);
    if (conflictBox.dataset.key === key) return;
    conflictBox.dataset.key = key;
    const needsAdmin = admin === false;
    const windows = store.status?.platform === 'windows';
    conflictBox.hidden = !list.length && !needsAdmin;
    const parts = [];
    if (list.length) {
      parts.push(note([
        h('strong', {}, t('conflicts')),
        h('ul', { class: 'conflicts' }, list.map((c) => {
          const stop = here ? btn(t('stop'), () => stopConflict(c, stop), { sm: true, title: t('stopTitle', { app: c.app }) }) : null;
          const keepOff = here && windows ? btn(t('keepOff'), () => stopAndKeepOff(c, keepOff), { sm: true, title: t('keepOffTitle', { app: c.app }) }) : null;
          return h('li', {}, h('span', {}, h('b', {}, c.app), ` (${c.devices}): ${c.processes.join(', ')}`),
            (stop || keepOff) && h('span', { class: 'conflict-actions' }, stop, keepOff));
        })),
        h('p', {}, windows
          ? t('conflictsWindows')
          : t('conflictsOther'),
        h('a', { href: '#/settings/pc/programs' }, t('settingsSystem')), t('listsEvery')),
      ], 'warn'));
    }
    if (needsAdmin && here) {
      // An account that isn't an administrator gets no button: it can't work there.
      const run = canElevate() ? btn(t('runAdmin'), () => runAsAdmin(run), { sm: true, primary: true }) : null;
      parts.push(note([
        h('strong', {}, t('noAdmin')),
        run ? h('span', {}, t('noAdminText')) : h('span', {}, notAdminText()),
        run ? h('a', { href: '#/settings/general/autostart' }, t('startSettings')) : null,
        run ? h('div', {}, run) : null,
      ], 'info'));
    }
    fill(conflictBox, h('div', { class: 'stack' }, parts));
  }

  async function stopConflict(c, button) {
    const ok = await confirmDialog({
      title: t('stopAsk', { app: c.app }),
      message: t('stopText', { processes: c.processes.join(', ') }),
      confirm: t('stopApp', { app: c.app }),
      danger: false,
    });
    if (!ok) return;
    await busy(button, async () => {
      try {
        const r = await api.post('/api/conflicts/stop', { app: c.app, processes: c.processes });
        const failed = Array.isArray(r?.failed) ? r.failed : [];
        if (failed.length) toast(t('failed', { app: c.app, failed: failed.join('; ') }), { kind: 'warn', timeout: 9000 });
        else toast(t('stopped', { app: c.app }), { kind: 'ok' });
        await loadDevices(true).catch(() => {});
        await refreshStatus();
      } catch (e) { reportError(e, t('stopFailed', { app: c.app })); }
    }, t('stopping'));
  }

  /** What an autostart entry is, in a few words. */
  const KINDS = ['run_user', 'run_machine', 'run_machine_32', 'startup_user', 'startup_all', 'task', 'service', 'packaged'];

  // Stop, after turning off what starts the program with Windows: the entries
  // are shown first, like the processes (`/api/conflicts/autostart`).
  async function stopAndKeepOff(c, button) {
    let a;
    try {
      a = (await api.get(`/api/conflicts/autostart?app=${encodeURIComponent(c.app)}`))?.autostart;
    } catch (e) { reportError(e, t('autostartFailed', { app: c.app })); return; }
    if (!a?.supported) { toast(t('onlyWindows'), { kind: 'warn' }); return; }
    const entries = (a.entries || []).filter((e) => e.switchable);
    const kept = (a.entries || []).filter((e) => !e.switchable);
    // "Keep it stopped", for services that know it (`POST /api/conflicts/keep-stopped`).
    const stopBox = h('input', { type: 'checkbox' });
    const line = (e) => h('li', {}, t('entry', { kind: KINDS.includes(e.kind) ? t(/** @type {any} */ (`kind.${e.kind}`)) : e.kind }), h('code', {}, e.label || e.name),
      e.command && e.command !== e.name ? [' (', h('code', {}, e.command), ')'] : null);
    const ok = await confirmDialog({
      title: t('keepOffAsk', { app: c.app }),
      message: t(entries.length ? 'keepOffText' : 'keepOffNothing', { processes: c.processes.join(', '), app: c.app }),
      details: h('div', { class: 'stack' },
        entries.length ? h('ul', { class: 'settings-list' }, entries.map(line)) : null,
        a.has_services ? h('p', { class: 'dlg-text' }, t('manual')) : null,
        a.warning ? h('p', { class: 'dlg-text' }, a.warning) : null,
        a.admin_needed ? h('p', { class: 'dlg-text' }, t('adminNeeded')) : null,
        kept.length ? h('p', { class: 'dlg-text' }, t('left', { names: kept.map((e) => e.label || e.name).join(', ') })) : null,
        h('p', { class: 'dlg-text' }, t('putBack')),
        h('label', { class: 'inline' }, stopBox, h('span', {}, t('alsoKeepStopped', { app: c.app })))),
      confirm: t('keepOff'),
      danger: false,
    });
    if (!ok) return;
    await busy(button, async () => {
      try {
        const off = await api.post('/api/conflicts/autostart', { app: c.app, start_with_windows: false, entries: entries.map((e) => e.id) }, { timeout: LONG_TIMEOUT });
        if (stopBox.checked) await api.post('/api/conflicts/keep-stopped', { app: c.app, keep_stopped: true });
        const stopped = await api.post('/api/conflicts/stop', { app: c.app, processes: c.processes });
        const failed = [...(Array.isArray(off?.failed) ? off.failed : []), ...(Array.isArray(stopped?.failed) ? stopped.failed : [])];
        if (failed.length) toast(t('failed', { app: c.app, failed: failed.join('; ') }), { kind: 'warn', timeout: 12000 });
        else toast(t('keptOff', { app: c.app }), { kind: 'ok' });
        await loadDevices(true).catch(() => {});
        await refreshStatus();
      } catch (e) { reportError(e, t('stopFailed', { app: c.app })); }
    }, t('stopping'));
  }

  async function runAsAdmin(button) {
    await busy(button, async () => {
      try {
        await askForAdmin();
        toast(t('restarts'), { kind: 'ok', timeout: 6000 });
      } catch (e) { reportError(e, t('restartFailed')); }
    }, t('waiting'));
  }

  /** Hardware on this PC whose module is off: turn it on from here, or dismiss the note. */
  function renderMissingModules() {
    const found = Array.isArray(store.status?.modules_missing) ? store.status.modules_missing : [];
    const missing = stillNamed(found, storage.get(FOUND_HIDDEN, []), foundKey.off);
    const key = JSON.stringify(missing);
    if (modBox.dataset.key === key) return;
    modBox.dataset.key = key;
    modBox.hidden = !missing.length;
    if (!missing.length) { fill(modBox); return; }
    const byModule = new Map();
    for (const f of missing) {
      if (!byModule.has(f.module)) byModule.set(f.module, { name: f.module_name, devices: [] });
      byModule.get(f.module).devices.push(`${f.vendor ? `${f.vendor} ` : ''}${f.name}`);
    }
    const buttons = [...byModule].map(([id, m]) => {
      const b = btn(t('turnOnModule', { name: m.name }), () => busy(b, async () => {
        try {
          await api.put(`/api/modules/${enc(id)}`, { installed: true }, { timeout: LONG_TIMEOUT });
          toast(t('isOn', { name: m.name }), { kind: 'ok' });
          await loadDevices(true).catch(() => {});
          await refreshStatus();
        } catch (e) { reportError(e, t('moduleFailed', { name: m.name })); }
      }, t('turningOn')), { primary: true, sm: true, icon: 'power' });
      return b;
    });
    fill(modBox, note([
      h('strong', {}, t('missing', { n: missing.length })),
      [...byModule.values()].map((m) => `${m.devices.join(', ')} (${m.name})`).join('; '), '.',
      h('div', { class: 'inline wrap' }, ...(here ? buttons : []), h('a', { class: 'btn sm ghost', href: '#/modules' }, t('modules')), dismissButton(modBox, missing.map(foundKey.off))),
    ], 'warn', 'modules'));
  }

  /** "Dismiss" for the devices the note in `box` names now. @param {HTMLElement} box @param {string[]} keys */
  function dismissButton(box, keys) {
    return btn(t('dismiss'), () => {
      storage.set(FOUND_HIDDEN, putAway(storage.get(FOUND_HIDDEN, []), keys));
      // The button goes: the focus goes on to what follows the note.
      const next = tabbables(document.body).find((el) => !box.contains(el) && (box.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING));
      renderExperimental();
      next?.focus({ preventScroll: true });
    }, { sm: true, ghost: true });
  }

  function renderExperimental() {
    renderConflicts();
    renderMissingModules();
    const found = stillNamed(experimentalFound(), storage.get(FOUND_HIDDEN, []), foundKey.exp);
    expBox.hidden = !found.length;
    const key = JSON.stringify(found);
    if (expBox.dataset.key === key) return;
    expBox.dataset.key = key;
    if (!found.length) { fill(expBox); return; }
    const turnOn = btn(t('turnOn'), () => busy(turnOn, async () => {
      try {
        await api.patch('/api/settings', { experimental_drivers: true });
        toast(t('turnedOn'), { kind: 'ok' });
        await loadDevices(true).catch(() => {});
        await refreshStatus();
        loadLayout(true).catch(() => {});
      } catch (e) { reportError(e, t('turnOnFailed')); }
    }, t('turningOn')), { primary: true, sm: true });
    fill(expBox, note([
      h('strong', {}, t('experimental', { n: found.length })), found.join(', '), '.',
      h('p', {}, t('experimentalText')),
      h('div', { class: 'inline wrap' }, here ? turnOn : null, dismissButton(expBox, found.map(foundKey.exp))),
    ], 'warn'));
  }
  renderExperimental();
  on('status', renderExperimental, signal);
}
