// @ts-check
// A module's own switches in its side sheet (pages/modules.js): today the families
// of memory sticks of "RGB memory sticks", which `GET /api/modules` sends as
// `switches` (key, label, devices, warning, needs, on). Each family is off until
// the user turns it on, after a question with its full warning; one that needs
// another waits for it. Saved as `smbus.dram_lighting` with `PATCH /api/settings`,
// from this PC only.

import { CdElement } from '../base/element.js';
import { html, live, nothing, repeat } from '../base/lit.js';
import { api, reportError } from '../core.js';
import { messages } from '../lib/i18n.js';
import { confirmDialog } from '../kit/dialog.js';
import { toast } from '../kit/toast.js';
import '../kit/help.js';
import '../kit/switch.js';

/** The words it shows, in one place for translations. The families' own words are the service's, by their key. */
const t = messages('modules.switches', {
  title: 'Families of sticks',
  about: 'About the families of sticks',
  help: 'Each family of sticks has its own switch, off until you turn it on. Candela looks for a family’s sticks only while its switch is on.',
  noneOn: 'No family is turned on yet',
  onlyHere: 'Only on the PC Candela runs on',
  needs: 'Needs {name}',
  askTitle: 'Turn on {name}?',
  turnOn: 'Turn on',
  isOn: '{name}: on',
  isOff: '{name}: off',
  failed: 'Couldn’t change {name}',
  ene_ddr5Label: 'ENE DDR5 sticks',
  ene_ddr5Devices: 'G.Skill Trident Z5 RGB and Trident Z5 Neo RGB',
  ene_ddr5Warning: 'Experimental and not yet tested on real sticks. The lighting chips share their wires with the chips that hold each stick’s settings, and a wrong write there can stop the PC from booting. Candela only looks for these sticks when the firmware’s memory table names G.Skill, reads at 0x70 plus each filled slot’s number, and writes only to chips that answer with the ENE signature and the version these sticks report. It searches at most once per boot: on some PCs repeated searches by other programs lost the sticks until a full shutdown. Close OpenRGB, SignalRGB and the memory and board makers’ lighting apps first.',
  ene_ddr4Label: 'ENE DDR4 sticks',
  ene_ddr4Devices: 'G.Skill Trident Z RGB, T-Force Delta RGB, GeIL Super Luce RGB',
  ene_ddr4Warning: 'Experimental and not yet tested on real sticks. These sticks all start at one shared address (0x77). With this switch alone Candela only finds sticks that already have an address of their own, given by another program or by the next switch, and never writes to 0x77; it reads there only when every filled slot holds a G.Skill, TeamGroup or GeIL stick. It reads at the ENE addresses (0x70-0x76 and 0x39-0x3D, not 0x39-0x3C beside a Crucial, Micron, Patriot or unnamed stick) only when the memory table names G.Skill, TeamGroup or GeIL, and writes only to chips that answered as ENE memory. The lighting chips share their wires with the chips that hold each stick’s settings; a wrong write there can stop the PC from booting.',
  ene_ddr4_moveLabel: 'Give ENE DDR4 sticks their own addresses',
  ene_ddr4_moveDevices: 'ENE DDR4 sticks still at 0x77',
  ene_ddr4_moveWarning: 'One public driver (OpenRGB) does this step, and it has open reports of memory buses that locked up during it. Writes to the sticks waiting at 0x77 so each takes an address of its own: the identity test’s register pointers, then two register writes per round. Every stick still at 0x77 receives them. Candela does it only after the chip at 0x77 passed the full ENE identity test, only when the memory table shows one kit of G.Skill, TeamGroup or GeIL sticks (the same maker and part number in every slot), never on DDR5 boards and never right after the PC woke up. The new addresses last until the PC is switched off and Candela can’t undo them: the firmware and other programs find the sticks there after a restart. OpenRGB’s move has hung some PCs after sleep or hibernation.',
  xtreemLabel: 'T-Force Xtreem sticks',
  xtreemDevices: 'T-Force Xtreem ARGB (DDR4)',
  xtreemWarning: 'Experimental, not yet tested, and known from one source only. Candela finds only sticks that another program already moved to an address of their own (0x70-0x76 or 0x39-0x3D, not 0x39-0x3C beside a Crucial, Micron, Patriot or unnamed stick); it doesn’t move them itself. It reads there only when the memory table names TeamGroup, and writes only to chips that answered with the Xtreem identity.',
  kingstonLabel: 'Kingston FURY and HyperX sticks',
  kingstonDevices: 'Kingston FURY Beast and Renegade RGB (still colours), HyperX Predator RGB and Fury RGB',
  kingstonWarning: 'Experimental and never tried on real sticks. The lighting chips share their wires with the chips that hold each stick’s settings, and a wrong write there can stop the PC from booting. Candela looks only when every filled slot is a Kingston stick without a register chip, and writes only to a chip that answered its identity to reads alone. Kingston sticks get still colours, at most one change a second, because whether they keep them after a power-off isn’t known. Close Kingston FURY CTRL first. When Candela stops, the sticks get back what they showed where they can; HyperX sticks their rainbow.',
  corsair_ddr4Label: 'Corsair DDR4 sticks',
  corsair_ddr4Devices: 'Vengeance RGB PRO, PRO SL and RS, Dominator Platinum RGB (DDR4)',
  corsair_ddr4Warning: 'Experimental and not yet tested on real sticks. The lighting chips share their wires with the chips that hold each stick’s settings, and a wrong write there can stop the PC from booting. Candela looks at 0x58 plus the number of each filled slot, only when the memory table lists nothing but Corsair DDR4 sticks and names one with addressable lighting (on Linux the kernel’s SPD files can tell the slots of a mixed kit), and writes only to a chip that answered with Corsair’s signature. Sticks with an older protocol are named but not lit. Close iCUE, OpenRGB and SignalRGB first.',
});

/** The families this page has words for. */
const KNOWN = ['ene_ddr5', 'ene_ddr4', 'ene_ddr4_move', 'xtreem', 'kingston', 'corsair_ddr4'];

/**
 * A family's words: this page's in the user's language, the service's for a family it doesn't know yet.
 * @param {any} s  a switch as the service sends it @param {'label' | 'devices' | 'warning'} part
 * @returns {string}
 */
export function switchWords(s, part) {
  if (!KNOWN.includes(s.key)) return String(s[part] || (part === 'label' ? s.key : ''));
  return t(/** @type {Parameters<typeof t>[0]} */ (`${s.key}${part[0].toUpperCase()}${part.slice(1)}`));
}

/** Where a module's switches are kept in the settings, by module. @type {Record<string, string[]>} */
const PLACE = { dram_lighting: ['smbus', 'dram_lighting'] };

/** @param {string[]} path @param {unknown} value @returns {Record<string, unknown>} */
const patchOf = (path, value) => /** @type {Record<string, unknown>} */ (path.reduceRight((/** @type {unknown} */ v, k) => ({ [k]: v }), value));

class ModuleSwitches extends CdElement {
  static properties = {
    module: { attribute: false },
    here: { attribute: false },
    pending: { state: true },
  };

  constructor() {
    super();
    /** @type {any} */
    this.module = null;
    this.here = true;
    /** The families being saved, with the value they get. @type {Record<string, boolean>} */
    this.pending = {};
  }

  /** @param {any} s @param {boolean} on */
  async #set(s, on) {
    const m = this.module, place = PLACE[m?.id];
    if (!place || s.key in this.pending) return;
    const name = switchWords(s, 'label');
    if (on && !(await confirmDialog({ heading: t('askTitle', { name }), message: switchWords(s, 'warning'), confirm: t('turnOn') }))) return;
    if (s.key in this.pending) return;
    this.pending = { ...this.pending, [s.key]: on };
    try {
      await api.patch('/api/settings', patchOf([...place, s.key], on));
      toast(t(on ? 'isOn' : 'isOff', { name }), { kind: 'ok' });
      this.dispatchEvent(new CustomEvent('changed', { bubbles: true, composed: true }));
    } catch (e) {
      reportError(e, t('failed', { name }));
    } finally {
      const { [s.key]: _, ...rest } = this.pending;
      this.pending = rest;
    }
  }

  render() {
    const list = Array.isArray(this.module?.switches) ? this.module.switches : [];
    if (!list.length) return nothing;
    const is = (/** @type {any} */ s) => this.pending[s.key] ?? !!s.on;
    const byKey = new Map(list.map((/** @type {any} */ s) => [s.key, s]));
    return html`<section class="mbs-part" data-part="switches" aria-label=${t('title')}>
      <div class="mbs-head"><h3>${t('title')}</h3><cd-help label=${t('about')} .text=${t('help')}></cd-help></div>
      ${list.some(is) ? nothing : html`<p class="mbs-none" data-role="none-on">${t('noneOn')}</p>`}
      <ul class="mb-items">${repeat(list, (/** @type {any} */ s) => s.key, (/** @type {any} */ s) => {
        const label = switchWords(s, 'label'), devices = switchWords(s, 'devices');
        const waits = s.needs && byKey.has(s.needs) && !is(byKey.get(s.needs));
        const off = !this.here || waits || s.key in this.pending;
        const why = !this.here ? t('onlyHere') : waits ? t('needs', { name: switchWords(byKey.get(s.needs), 'label') }) : '';
        return html`<li class="mb-item" data-switch=${s.key}>
          <span class="mb-item-name" title=${label}>${label}</span>
          <span class="mb-item-sub" title=${why || devices}>${why || devices}</span>
          <span class="mb-item-act"><cd-switch hide-label label=${label} .checked=${live(is(s))} ?disabled=${off} title=${why || nothing}
            @change=${(/** @type {Event} */ e) => { const el = /** @type {any} */ (e.currentTarget); const want = el.checked; el.checked = is(s); this.#set(s, want); }}></cd-switch></span>
        </li>`;
      })}</ul>
    </section>`;
  }
}
customElements.define('cd-module-switches', ModuleSwitches);
