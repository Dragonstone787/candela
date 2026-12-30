// @ts-check
// The kit page's overlays (kit.js shows them in each theme): popovers, menus,
// tooltips and sheets.

import { html } from '../base/lit.js';
import { toast } from '../kit/index.js';
import { actions, copyName, copyValue, menuItems } from '../kit/menu.js';

/** @type {import('../kit/menu.js').MenuItem[]} */
const MENU = [
  { label: 'Rename', icon: 'edit', value: 'rename' },
  { label: 'Duplicate', icon: 'dup', value: 'duplicate' },
  { label: 'Pinned to the dashboard', checked: true, value: 'pin' },
  { group: 'Show as' },
  { label: 'Number', checked: true, radio: true, value: 'number' },
  { label: 'Graph', checked: false, radio: true, value: 'graph', detail: 'The last 10 minutes' },
  { separator: true },
  { label: 'Export', icon: 'download', disabled: true, detail: 'Needs firmware 2.1' },
  { label: 'Remove', icon: 'trash', danger: true, value: 'remove' },
];

/** @param {Event} e */
const closeHere = (e) => /** @type {import('../kit/popover.js').CdPopover | null} */ (/** @type {Element} */ (e.target).closest('cd-popover'))?.hide();

/** @param {CustomEvent} e */
const chosen = (e) => toast(`${e.detail.item.label} chosen`, { kind: 'info' });

/** The sheet's content: a catalogue to pick from, as the dashboard's editor has. */
const sheetBody = () => html`<cd-stack>
  <cd-prose><p>Pick a card to add. The page beside a sheet stays in use; a modal one dims it.</p></cd-prose>
  <cd-field label="Find a card" type="search" placeholder="Temperature, fan, clock…"></cd-field>
  <cd-list label="Cards">${['Temperature', 'Fan speed', 'Clock', 'Graph', 'Power'].map((c) => html`<cd-item heading=${c} description="1 × 1" open></cd-item>`)}</cd-list>
</cd-stack>`;

/** @param {Event} e  Opens the sheet beside the button. */
const openSheet = (e) => {
  const sheet = /** @type {import('../kit/sheet.js').CdSheet | null} */ (/** @type {Element} */ (e.target).closest('cd-card')?.querySelector(`cd-sheet[heading="${/** @type {HTMLElement} */ (e.currentTarget).dataset.sheet}"]`) ?? null);
  sheet?.show();
};

/** The context menu's sample: three fans, each with its actions, shown by its "⋯" and by a right click. */
const FANS = [['Port 1', '1,180 rpm'], ['Port 2', '920 rpm'], ['Pump', '2,400 rpm']];

/** @param {string} name @param {string} value @returns {import('../kit/menu.js').Actions} */
const fanActions = (name, value) => ({
  name,
  items: () => [
    { label: 'Open', icon: 'fan', run: () => toast(`${name} opened`) },
    { label: 'Rename…', icon: 'edit', run: () => toast(`Rename ${name}`) },
    { label: 'Identify', icon: 'identify', run: () => toast(`${name} identified`) },
    copyName(name),
    copyValue(value),
    { separator: true },
    { label: 'Remove', icon: 'trash', danger: true, run: () => toast(`${name} removed`) },
  ],
});

/** Rows with a context menu, and a field where the browser's own menu stays. */
const contextSample = () => html`<cd-card heading="Context menu">
  <cd-prose><p>A right click on a row shows its actions at the pointer: the same as its “⋯”. Shift+F10 or the Menu key opens it for the row with the focus. Text fields, selected text and links in the text keep the browser’s menu, and Shift with a right click always shows the browser’s.</p></cd-prose>
  <cd-list label="Fans" data-sample="context-menu">${FANS.map(([name, value]) => {
    const spec = fanActions(name, value);
    return html`<cd-item ${actions(spec)} icon="fan" heading=${name} description=${value} .end=${html`<cd-menu label=${`More for ${name}`} placement="bottom-end" .items=${menuItems(spec)}>
      <cd-button small ghost icon-only icon="more" label=${`More for ${name}`}></cd-button></cd-menu>`}></cd-item>`;
  })}</cd-list>
  <cd-field label="A note" value="Right click here: the browser’s menu"></cd-field>
</cd-card>`;

export function overlayCards() {
  const form = () => html`<cd-stack>
    <cd-field label="Name" value="CPU fan"></cd-field>
    <cd-toolbar><cd-button small label="Cancel" @click=${closeHere}></cd-button><cd-button small primary label="Save" @click=${closeHere}></cd-button></cd-toolbar>
  </cd-stack>`;
  return html`<cd-card heading="Popovers and menus">
    <cd-toolbar>
      <cd-popover label="Rename the fan" .content=${form}><cd-button icon="edit" label="Rename…"></cd-button></cd-popover>
      <cd-popover label="About the reading" initial-focus="none" placement="top-start"
        .content=${html`<cd-prose><p>Read from the cooler every second. It shows over everything and closes with Escape or a click elsewhere.</p></cd-prose>`}>
        <cd-button ghost icon="info" label="Shows only"></cd-button>
      </cd-popover>
      <cd-menu label="More for the CPU fan" placement="bottom-end" .items=${MENU} @select=${chosen}>
        <cd-button icon-only icon="more" label="More for the CPU fan"></cd-button>
      </cd-menu>
      <cd-menu .items=${MENU.slice(0, 2)} @select=${chosen}><cd-button small icon="plus" label="Add"></cd-button></cd-menu>
    </cd-toolbar>
    <cd-grid min="200px" gap="s">
      <cd-menu inline label="A menu, open" .items=${MENU}></cd-menu>
      <cd-popover inline label="A popover, open" .content=${form}></cd-popover>
    </cd-grid>
  </cd-card>
  ${contextSample()}
  <cd-card heading="Tooltips">
    <cd-toolbar>
      <cd-tooltip text="Sync all lighting to this device"><cd-button icon-only icon="link" label="Sync"></cd-button></cd-tooltip>
      <cd-tooltip text="Identify"><cd-button icon-only icon="identify" label="Identify"></cd-button></cd-tooltip>
      <cd-tooltip text="Ctrl+Z" placement="bottom"><cd-button icon="undo" label="Undo"></cd-button></cd-tooltip>
    </cd-toolbar>
    <div class="kit-pop kit-tip kit-tip-sample" role="tooltip" data-part="tooltip">A tooltip, shown</div>
  </cd-card>
  <cd-card heading="Sheets">
    <cd-toolbar>
      <cd-button icon="plus" label="Add a card" data-sheet="Add a card" @click=${openSheet}></cd-button>
      <cd-button label="Open a modal sheet" data-sheet="Card settings" @click=${openSheet}></cd-button>
    </cd-toolbar>
    <cd-sheet heading="Add a card" .body=${sheetBody}></cd-sheet>
    <cd-sheet heading="Card settings" modal .body=${() => html`<cd-form><cd-field layout="row" label="Title" value="CPU" autofocus></cd-field></cd-form>`}
      .footer=${html`<cd-button label="Cancel" @click=${(/** @type {Event} */ e) => /** @type {any} */ (/** @type {Element} */ (e.target).closest('cd-sheet'))?.hide()}></cd-button><cd-button primary label="Save"></cd-button>`}></cd-sheet>
    <cd-sheet inline heading="A sheet, peek" .body=${sheetBody}></cd-sheet>
    <cd-sheet inline size="full" heading="A sheet, full" .body=${sheetBody}
      .footer=${html`<cd-button label="Cancel"></cd-button><cd-button primary label="Add"></cd-button>`}></cd-sheet>
  </cd-card>`;
}
