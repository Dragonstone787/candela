// @ts-check
// The kit page (#/kit, not in the navigation): every component of the kit in each
// of its states, in the light and the dark theme side by side, and the layout
// components at work. The browser tests and the screenshots use it.

import { PAGES } from '../core.js';
import { litPage } from '../base/page.js';
import { CdElement } from '../base/element.js';
import { html } from '../base/lit.js';
import { uid } from '../lib/util.js';
import { openDialog, confirmDialog, toast, Trend } from '../kit/index.js';
import { overlayCards } from './kit-overlays.js';
import { inputCards } from './kit-inputs.js';
import { messageCards } from './kit-messages.js';
import { artCard, clockChartCard, coolingCard, dashboard, graphsCard, pretendPc, readingsCard, runPretend, sensorsCard, tableCard } from './kit-data.js';
import { themeSamples, themesCard } from './kit-theme.js';

const SPEEDS = [{ value: 'auto', label: 'Automatic' }, { value: 'quiet', label: 'Quiet' }, { value: 'max', label: 'Full speed' }];
const SOURCES = [
  { value: 'cpu.temp', label: 'CPU package', group: 'Processor' },
  { value: 'cpu.load', label: 'CPU load', group: 'Processor' },
  { value: 'gpu.temp', label: 'GPU core', group: 'Graphics card' },
  { value: 'aio.coolant_temp', label: 'Coolant', group: 'Cooler' },
];
const POWER = [{ value: 'none', label: 'Nothing' }, { value: 'shutdown', label: 'Shut down' }, { value: 'sleep', label: 'Sleep' }];
/** More choices than a phone has room for: they scroll sideways. */
const CURVES = ['Silent', 'Quiet', 'Balanced', 'Performance', 'Full speed'].map((label) => ({ value: label.toLowerCase(), label }));
const MANY = ['Readings', 'Calculated', 'Alerts', 'Graphs', 'Logging', 'Sources', 'Export'].map((label) => ({ value: label.toLowerCase(), label, href: `#/kit/${label.toLowerCase()}` }));
const VIEWS = [{ value: 'one', label: 'Readings' }, { value: 'two', label: 'Calculated' }, { value: 'three', label: 'Alerts' }, { value: 'four', label: 'Archived', disabled: true }];
/** Tabs in the page, as a device's: what it does, then how it is set up after a thin line. */
const LINE = [{ value: 'lighting', label: 'Lighting' }, { value: 'fans', label: 'Fans' }, { value: 'layout', label: 'LED layout', sep: true }, { value: 'about', label: 'About' }];
const LONG = 'Long help goes behind the question mark beside the label, so the form stays short: it opens a popover that Escape or a click elsewhere closes.';

/** A trend that rises and falls, for the value table. @param {number} base @param {number} swing */
function trend(base, swing) {
  const t = new Trend(60);
  for (let k = 0; k < 60; k++) t.push(base + swing * Math.sin(k / 6) + (k % 7) * swing * 0.05);
  return t;
}

const TABLE = [
  {
    key: 'temps', heading: 'Temperatures', icon: 's-temperature', rows: [
      { key: 'cpu', label: 'CPU package', value: '54.2', unit: '°C', min: '38.0', avg: '49.5', max: '71.3', trend: trend(52, 6) },
      { key: 'gpu', label: 'GPU core with a name long enough to be cut short', value: '61.0', unit: '°C', min: '40.5', avg: '57.9', max: '74.0', trend: trend(60, 4) },
    ],
  },
  {
    key: 'fans', heading: 'Fans', icon: 'devices', rows: [
      { key: 'cpu-fan', label: 'CPU fan', value: '1 210', unit: 'rpm', min: '880', avg: '1 105', max: '1 640', trend: trend(1200, 120) },
      { key: 'pump', label: 'Pump', value: '2 640', unit: 'rpm', min: '2 600', avg: '2 630', max: '2 700', trend: trend(2640, 20) },
    ],
  },
];

class KitPage extends CdElement {
  static properties = {
    view: { state: true },
    closed: { state: true },
    opened: { state: true },
    showing: { state: true },
    tick: { state: true },
    themes: { state: true },
  };

  constructor() {
    super();
    this.view = 'one';
    /** The split's item open in its detail, and which pane a narrow split shows. */
    this.opened = 'CPU';
    /** @type {'list' | 'detail'} */
    this.showing = 'list';
    /** The pretend PC the data components show, and its second. */
    this.pc = pretendPc();
    this.tick = 0;
    /** The value table's closed groups: the table leaves that state to its owner. */
    this.closed = new Set(['fans']);
    /** @type {string[]} */
    this.route = [];
    /** The theme cards' samples, once the engine has made their colours. @type {import('./kit-theme.js').ThemeSample[] | null} */
    this.themes = null;
  }

  connectedCallback() {
    super.connectedCallback();
    runPretend(this.pc, () => { this.tick++; }, this.life);
    if (!this.themes) themeSamples().then((s) => { this.themes = s; });
  }

  /** @param {string} name */
  #flash(name) {
    toast(`${name} pressed`, { kind: 'ok' });
  }

  /** @param {string} key @param {boolean} collapsed */
  #group(key, collapsed) {
    const next = new Set(this.closed);
    if (collapsed) next.add(key); else next.delete(key);
    this.closed = next;
  }

  #dialog() {
    let name = 'Coolant';
    const d = openDialog({
      heading: 'Rename the sensor',
      body: html`<cd-form><cd-field layout="row" label="Name" .value=${name} autofocus
        @input=${(/** @type {Event} */ e) => { name = /** @type {any} */ (e.target).value; }}></cd-field></cd-form>`,
      footer: html`<cd-button label="Cancel" @click=${() => d.tryClose()}></cd-button><cd-button primary label="Save" @click=${() => d.close()}></cd-button>`,
      unsaved: () => (name !== 'Coolant' ? 'the new name' : null),
    });
  }

  async #confirm() {
    const yes = await confirmDialog({ heading: 'Delete “Coolant”?', message: 'The alert stops watching the coolant.' });
    toast(yes ? 'Deleted' : 'Kept', { kind: yes ? 'ok' : 'info' });
  }

  buttons() {
    return html`<cd-card heading="Buttons">
      <cd-toolbar>
        <cd-button label="Default" @click=${() => this.#flash('Default')}></cd-button>
        <cd-button primary label="Primary"></cd-button>
        <cd-button ghost label="Ghost"></cd-button>
        <cd-button danger label="Danger"></cd-button>
        <cd-button danger primary label="Delete"></cd-button>
      </cd-toolbar>
      <cd-toolbar>
        <cd-button icon="plus" label="With an icon"></cd-button>
        <cd-button small label="Small"></cd-button>
        <cd-button small primary icon="check" label="Small primary"></cd-button>
        <cd-button icon-only icon="edit" label="Edit"></cd-button>
        <cd-button icon-only small danger icon="trash" label="Delete"></cd-button>
        <cd-button icon-only icon="link" label="Linked" .pressed=${true}></cd-button>
      </cd-toolbar>
      <cd-toolbar>
        <cd-button disabled label="Disabled"></cd-button>
        <cd-button primary disabled label="Primary, disabled"></cd-button>
        <cd-button busy busy-label="Saving…" label="Save"></cd-button>
        <cd-button busy primary icon="check" label="Apply"></cd-button>
        <cd-button busy icon-only icon="refresh" label="Look again"></cd-button>
        <cd-button label="Busy for 2 s" @click=${(/** @type {Event} */ e) => /** @type {import('../kit/button.js').CdButton} */ (e.currentTarget).run(() => new Promise((ok) => { setTimeout(ok, 2000); }))}></cd-button>
      </cd-toolbar>
    </cd-card>`;
  }

  fields() {
    return html`<cd-card heading="Fields">
      <cd-field label="Name" value="Coolant" help="Shown in lists and alerts."></cd-field>
      <cd-field label="Limit" type="number" value="40" unit="°C" size="s" min="0" max="120"></cd-field>
      <cd-field label="Search" hide-label type="search" placeholder="Filter sensors"></cd-field>
      <cd-field label="Name" required error="A name is needed." value=""></cd-field>
      <cd-field label="Address" disabled value="192.168.1.20"></cd-field>
      <cd-field label="Reference with long help" .help=${LONG} value="Room"></cd-field>
    </cd-card>`;
  }

  choices() {
    return html`<cd-card heading="Switches, choices and sliders">
      <cd-switch label="Start with Windows" checked></cd-switch>
      <cd-switch label="Show in the tray"></cd-switch>
      <cd-switch label="Off and disabled" disabled></cd-switch>
      <cd-switch label="On and disabled" checked disabled></cd-switch>
      <cd-switch label="Remote access" help="Other computers on the network can open this website."></cd-switch>
      <cd-switch label="Wake on alert" .help=${LONG}></cd-switch>
      <cd-select label="Fan speed" .options=${SPEEDS} value="quiet"></cd-select>
      <cd-select label="Sensor" .options=${SOURCES} value="gpu.temp" help="Grouped by the hardware it reads."></cd-select>
      <cd-select label="Unknown value" .options=${SPEEDS} value="turbo"></cd-select>
      <cd-select label="Small" small .options=${SPEEDS} value="auto"></cd-select>
      <cd-select label="Disabled" disabled .options=${SPEEDS} value="auto"></cd-select>
      <cd-select label="With an error" error="Pick a speed this fan supports." .options=${SPEEDS} value="max"></cd-select>
      <cd-segmented label="When it fires" .options=${POWER} value="none"></cd-segmented>
      <cd-segmented label="Small" small .options=${POWER} value="sleep"></cd-segmented>
      <cd-segmented label="Disabled" disabled .options=${POWER} value="shutdown"></cd-segmented>
      <cd-segmented label="Fan curve" .options=${CURVES} value="performance" help="More than fit on a phone: the line scrolls sideways."></cd-segmented>
      <cd-slider label="Brightness" percent value="0.6"></cd-slider>
      <cd-slider label="Clock offset" min="-200" max="200" step="5" value="-75" unit="MHz"></cd-slider>
      <cd-slider label="Disabled" disabled percent value="0.3"></cd-slider>
    </cd-card>`;
  }

  surfaces() {
    const panel = uid('kit-panel');
    return html`<cd-card heading="A card" hint="with a hint" help="Help about the card, behind its question mark."
        .actions=${html`<cd-button small label="Action"></cd-button>`}>
        <cd-prose><p>A card groups what belongs together. Its content is whatever the page puts in it.</p></cd-prose>
      </cd-card>
      <cd-card heading="Collapsible" hint="2 readings" collapsible flush>
        <cd-value-table caption="Collapsible card" name-label="Sensor" collapsible .groups=${TABLE.map((g) => ({ ...g, collapsed: this.closed.has(g.key) }))}
          @group-toggle=${(/** @type {CustomEvent} */ e) => this.#group(e.detail.key, e.detail.collapsed)}></cd-value-table>
      </cd-card>
      <cd-card heading="Collapsed" hint="12 readings" collapsible collapsed flush><cd-empty heading="Hidden"></cd-empty></cd-card>
      <cd-card heading="Tabs">
        <cd-tabs label="Sensors views" .items=${VIEWS.map((v) => ({ ...v, href: `#/kit/${v.value}` }))} value="one"></cd-tabs>
        <cd-tabs label="Many views" .items=${MANY} value="sources"></cd-tabs>
        <cd-tabs label="Sample tabs" .items=${VIEWS} .value=${this.view} panel=${panel}
          @change=${(/** @type {Event} */ e) => { this.view = /** @type {any} */ (e.target).value; }}></cd-tabs>
        <cd-note id=${panel} text=${`The panel of the “${VIEWS.find((v) => v.value === this.view)?.label}” tab.`}></cd-note>
        <cd-tabs look="line" label="Line tabs" .items=${LINE} value="lighting"></cd-tabs>
      </cd-card>
      <cd-card heading="Dialogs">
        <cd-toolbar>
          <cd-button label="Open a dialog" @click=${() => this.#dialog()}></cd-button>
          <cd-button danger label="Ask to confirm" @click=${() => this.#confirm()}></cd-button>
          <cd-button label="Show a toast" @click=${() => toast('Profile saved', { kind: 'ok' })}></cd-button>
          <cd-button label="Delete, with Undo" @click=${() => toast('“Coolant” deleted', { kind: 'ok', undo: () => toast('“Coolant” is back', { kind: 'ok' }) })}></cd-button>
        </cd-toolbar>
        <cd-dialog inline open heading="A dialog"
          .body=${html`<cd-prose><p>Escape, × and Cancel close it; with unsaved work it asks first.</p></cd-prose>`}
          .footer=${html`<cd-button label="Cancel"></cd-button><cd-button primary label="Save"></cd-button>`}></cd-dialog>
      </cd-card>
      <cd-card heading="Toasts">
        <cd-toast kind="info" .message=${'Copied to the clipboard'} timeout="0"></cd-toast>
        <cd-toast kind="ok" .message=${'Profile saved'} timeout="0"></cd-toast>
        <cd-toast kind="warn" .message=${'The fan stopped answering'} .action=${{ label: 'Retry', run: () => {} }} timeout="0"></cd-toast>
        <cd-toast kind="error" .message=${"Couldn't save the profile: the disk is full"} timeout="0"></cd-toast>
        <cd-toast kind="ok" .message=${'“Coolant” deleted'} .action=${{ label: 'Undo', run: () => {} }}></cd-toast>
      </cd-card>`;
  }

  states() {
    return html`<cd-card heading="Badges, notes and empty states">
        <cd-toolbar>
          <cd-badge>Plain</cd-badge><cd-badge tone="ok">Watching</cd-badge><cd-badge tone="warn" icon="warn">Not working</cd-badge><cd-badge tone="bad">Fired</cd-badge>
          <cd-help label="About badges" .text=${['A badge is a short state.', 'Its colour says if all is well.']}></cd-help>
        </cd-toolbar>
        <cd-note text="A hint in the flow of the page."></cd-note>
        <cd-note tone="ok" heading="Connected." text="The service answers."></cd-note>
        <cd-note tone="warn" heading="LibreHardwareMonitor" text="Not running: start it, or turn the source off in Settings."></cd-note>
        <cd-note tone="bad" heading="Couldn't load the sensors." text="The service didn't answer."></cd-note>
        <cd-empty heading="No alerts yet" text="An alert watches a sensor and acts when it goes too high."
          .actions=${html`<cd-button primary icon="plus" label="Add an alert"></cd-button>`}></cd-empty>
      </cd-card>
      <cd-card heading="Lists" flush>
        <cd-list label="Samples">
          <cd-item heading="Coolant above 40 °C" description="Watching the coolant" .start=${html`<cd-switch hide-label label="Coolant alert on" checked></cd-switch>`}
            value="36.5 °C" .end=${html`<cd-badge tone="ok">Watching</cd-badge>`} open></cd-item>
          <cd-item heading="GPU too hot" description="Above 90 °C for 5 s · Shows a notice" status="On for 2 min: GPU core at 91 °C" tone="bad" .start=${html`<cd-switch hide-label label="GPU alert on" checked></cd-switch>`}
            value="91.0 °C" value-tone="bad" .end=${html`<cd-badge tone="bad">Fired</cd-badge>`} open></cd-item>
          <cd-item heading="Room" description="Below 15 °C for 60 s" status="Needs a fix: the sensor it reads is gone" tone="warn" .start=${html`<cd-switch hide-label label="Room alert on"></cd-switch>`}
            value="–" value-tone="faint" dim open></cd-item>
          <cd-item icon="s-power" heading="Total power" description="CPU + GPU" value="412 W" open></cd-item>
          <cd-item icon="s-temperature" heading="A row that opens nothing" description="Plain"></cd-item>
        </cd-list>
      </cd-card>
      <cd-card heading="A form">
        <cd-form>
          <cd-field layout="row" label="Name" value="Coolant"></cd-field>
          <cd-select layout="row" label="Sensor" .options=${SOURCES} value="aio.coolant_temp"></cd-select>
          <cd-field layout="row" label="Above" type="number" size="s" unit="°C" value="40" help="It fires when the value stays above this."></cd-field>
          <cd-segmented layout="row" label="Then" .options=${POWER} value="none"></cd-segmented>
          <cd-switch layout="row" label="Notify" text="Show a notification" checked .help=${LONG}></cd-switch>
          <cd-slider layout="row" label="Hold" min="0" max="60" value="10" unit="s"></cd-slider>
          <cd-form-row label="Custom" .content=${html`<cd-badge>Any content</cd-badge>`} group></cd-form-row>
        </cd-form>
      </cd-card>
      <cd-card heading="Setting rows" flush>
        <cd-setting-row heading="Open the window at start" description="Shows Candela's window when the service starts." .help=${LONG}
          .content=${html`<cd-switch hide-label label="Open the window at start" checked></cd-switch>`}></cd-setting-row>
        <cd-setting-row heading="Frame rate" description="How often effects are drawn." state="saving"
          .content=${html`<cd-number hide-label label="Frame rate" value="60" min="10" max="240" unit="fps"></cd-number>`}></cd-setting-row>
        <cd-setting-row heading="Global brightness" state="failed" message="The service didn't answer."
          .content=${html`<cd-slider hide-label label="Global brightness" min="0" max="100" value="80" unit="%"></cd-slider>`}></cd-setting-row>
        <cd-setting-row heading="Listen on" description="Where other computers reach Candela." pending
          restarts="Applying restarts the service's web server; this page connects again."
          .content=${html`<cd-input hide-label label="Listen on" value="0.0.0.0:7777"></cd-input>`}></cd-setting-row>
        <cd-setting-row heading="Sensor sources" description="Where Candela reads temperatures from." locked="Set on the PC Candela runs on."
          .content=${html`<cd-switch hide-label label="Sensor sources" disabled></cd-switch>`}></cd-setting-row>
      </cd-card>`;
  }

  /** @param {'light' | 'dark'} theme */
  pane(theme) {
    return html`<cd-section data-theme=${theme} heading=${theme === 'light' ? 'Light' : 'Dark'}>
      <cd-grid pack min="300px">${this.buttons()}${this.fields()}${this.choices()}${this.surfaces()}${this.states()}${overlayCards()}${inputCards()}${messageCards()}${readingsCard(this.pc)}${graphsCard(this.pc)}${sensorsCard(this.pc)}${coolingCard(this.pc)}${clockChartCard()}${tableCard()}${artCard(this.pc)}${themesCard(this.themes, theme)}</cd-grid>
    </cd-section>`;
  }

  layouts() {
    const cards = ['CPU', 'GPU', 'Board', 'Memory', 'Storage', 'Cooler'];
    return html`<cd-section heading="Layout" description="The page frame fills the window; grids, splits and cards adapt to the width they get.">
      <cd-toolbar text="A toolbar">
        <cd-field grow hide-label label="Filter" type="search" placeholder="Filter"></cd-field>
        <cd-button icon="reset" label="Reset"></cd-button>
        <cd-button end primary icon="plus" label="Add"></cd-button>
      </cd-toolbar>
      <cd-grid min="200px" gap="s">${cards.map((c) => html`<cd-card heading=${c}><cd-prose><p>A cell of a grid, at least 200 px wide.</p></cd-prose></cd-card>`)}</cd-grid>
      <cd-grid pack min="200px" gap="s">${cards.map((c, i) => html`<cd-card heading=${c}><cd-prose>
        ${[0, 1, 2].slice(0, 1 + (i * 2) % 3).map(() => html`<p>Packed: each card goes into the column that is free first.</p>`)}
      </cd-prose></cd-card>`)}</cd-grid>
      <cd-split showing=${this.showing} back-label="All things" @back=${() => { this.showing = 'list'; }}>
        <cd-list label="Things">${cards.slice(0, 3).map((c) => html`<cd-item heading=${c} description="In the list" open ?selected=${this.opened === c}
          @open=${() => { this.opened = c; this.showing = 'detail'; }}></cd-item>`)}</cd-list>
        <cd-card heading=${this.opened}>
          <cd-stack>
            <cd-prose><p>Beside the list where both fit. Narrower than 768 px, the list or this detail, with a back button.</p></cd-prose>
            <cd-note text="A stack puts what it holds under each other, with even space between."></cd-note>
            <cd-toolbar><cd-button label="Cancel"></cd-button><cd-button primary label="Save"></cd-button></cd-toolbar>
          </cd-stack>
        </cd-card>
      </cd-split>
      <cd-prose>
        <p>Prose keeps each line to a length that is easy to read, however wide the window is. Only text does this; everything else uses the width it gets, up to the edges of an ultrawide screen.</p>
        <p>A second paragraph, to show the space between them.</p>
      </cd-prose>
    </cd-section>`;
  }

  render() {
    // The two themes side by side where both fit at 560 px, each taking half of a wider window.
    return html`<cd-page heading="Components" description="Every component of the kit in each of its states, in both themes.">
      <cd-grid min="max(560px, calc(50% - 12px))" gap="l">${this.pane('light')}${this.pane('dark')}</cd-grid>
      <cd-section heading="Composed" description="The data components together as a dashboard places them: two columns for every 360 px of width, rows of 84 px, each component filling its card.">${dashboard(this.pc)}</cd-section>
      ${this.layouts()}
    </cd-page>`;
  }
}
customElements.define('cd-kit-page', KitPage);

PAGES.kit = litPage('cd-kit-page', { title: 'Components' });
