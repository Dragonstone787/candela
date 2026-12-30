// The device rule editor: a USB device Candela doesn't know by its ids, opened by
// a module's driver as a device it does know (a new revision, a rebadged one).

import { api, toast } from '../core.js';
import { html } from '../base/lit.js';
import { openDialog } from '../kit/dialog.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/form-row.js';
import '../kit/help.js';
import '../kit/input.js';
import '../kit/layout.js';
import '../kit/select.js';
import { shareButton, shareText } from './share.js';
import { parseUsbId } from '../lib/hardware.js';
import { messages } from '../lib/i18n.js';

const tr = messages('modules.device-rule', {
  badId: 'Enter the USB id as vendor:product, e.g. 0cf2:a1f0.',
  edit: 'Edit {name}',
  newOne: 'New device rule',
  lead: 'This module’s driver opens an unknown USB device as one it knows.',
  about: 'About device rules',
  aboutText: 'For a new revision of a hub, or the same controller under another brand. It only works when the device really speaks the same protocol.',
  aboutText2: 'Devices opened by a rule are experimental: Candela uses them with experimental drivers on.',
  aboutText3: 'A rule can’t name a device whose driver runs fans, a pump or power.',
  name: 'Name',
  vendor: 'Vendor',
  usbId: 'USB id',
  usbIdHelp: 'Vendor and product id of the new device. In Windows: Device Manager → the device → Details → Hardware Ids.',
  openedLike: 'Opened like',
  id: 'Id',
  fixedId: 'Fixed once saved',
  idHelp: 'How files know it',
  description: 'Description',
  author: 'Author',
  cancel: 'Cancel',
  save: 'Save',
  saveNew: 'Save device rule',
  saving: 'Saving…',
  saved: 'Saved; Candela looked for your devices again',
});

export { parseUsbId };

/** An id from a name: `user.uni_hub_rev_3`. */
export const ruleSlug = (name) => `user.${String(name || 'device').toLowerCase().normalize('NFKD').replace(/\p{M}/gu, '').replace(/[^a-z0-9]+/g, '_').replace(/^_+|_+$/g, '').slice(0, 50) || 'device'}`;

/** The file of a rule, in a fixed order. */
export function ruleFile(r) {
  const out = { format: 'candela.device/1', id: r.id, name: r.name, vendor: r.vendor || '', usb: r.usb, like: r.like };
  if (r.description) out.description = r.description;
  if (r.author) out.author = r.author;
  out.version = Math.max(1, Math.round(Number(r.version) || 1));
  return out;
}

/**
 * Opens the editor. `rule`: the rule to change (a copy is made), or null for a new
 * one; `likes`: the devices it can be opened like, `[{ name, vid, pid }]` (a
 * module's devices with USB ids);
 * `vendor`: the new rule's maker to start with; `onSaved()` after saving. Returns the
 * dialog.
 * @param {{ rule?: any, likes?: any[], usb?: string, vendor?: string, onSaved?: () => void }} [options]
 * @returns {import('../kit/dialog.js').CdDialog}
 */
export function openRuleEditor({ rule = null, likes = [], usb = '', vendor = '', onSaved } = {}) {
  const existing = rule?.id || null;
  const d = rule ? structuredClone(rule) : { id: '', name: '', vendor, usb: parseUsbId(usb) || { vid: '', pid: '' }, like: likes[0] ? { vid: likes[0].vid, pid: likes[0].pid } : { vid: '', pid: '' }, description: '', author: '', version: 1 };
  let idTouched = !!existing;
  let error = '';
  const likeKey = (x) => `${x.vid}:${x.pid}`;
  const options = likes.map((x) => ({ value: likeKey(x), label: `${x.name} (${likeKey(x)})` }));
  if (d.like?.vid && !options.some((o) => o.value === likeKey(d.like))) options.unshift({ value: likeKey(d.like), label: likeKey(d.like) });
  let usbText = d.usb?.vid ? `${d.usb.vid}:${d.usb.pid}` : '';
  /** A text field of the rule. */
  const field = (label, key, maxlength, set = (v) => { d[key] = v; }) => html`<cd-input layout="row" label=${label} maxlength=${maxlength} .value=${d[key] || ''}
    @input=${(e) => { set(e.target.value ?? ''); dlg.requestUpdate(); }}></cd-input>`;

  async function save() {
    error = '';
    if (!d.usb?.vid) {
      error = tr('badId');
      dlg.requestUpdate();
      dlg.querySelector('[data-field="usb"]')?.focus();
      return;
    }
    try {
      const r = await api.post('/api/import', { kind: 'device', text: shareText(ruleFile(d)), save: true, replace: !!existing });
      const notes = Array.isArray(r?.notes) ? r.notes.filter(Boolean) : [];
      toast(notes.length ? `${tr('saved')}. ${notes.join(' ')}` : tr('saved'), { kind: 'ok', timeout: notes.length ? 8000 : 4000 });
      dlg.close();
      onSaved?.(d.id);
    } catch (e) { error = e.message; dlg.requestUpdate(); }
  }

  const share = shareButton({ kind: 'device', file: () => ({ name: `${d.id || 'device'}.json`, text: shareText(ruleFile(d)) }), sm: false });
  share.classList.add('left');
  const dlg = openDialog({
    heading: existing ? tr('edit', { name: d.name || d.id }) : tr('newOne'),
    size: 'm',
    body: () => html`<cd-stack gap="l">
      <p class="dlg-text">${tr('lead')} <cd-help label=${tr('about')} .text=${[
    tr('aboutText'),
    tr('aboutText2'),
    tr('aboutText3')]}></cd-help></p>
      <cd-form>
        <cd-input autofocus layout="row" label=${tr('name')} maxlength="80" placeholder=${'Aura LED controller (rev. 3)'} .value=${d.name}
          @input=${(e) => { d.name = e.target.value ?? ''; if (!idTouched) d.id = ruleSlug(d.name); dlg.requestUpdate(); }}></cd-input>
        ${field(tr('vendor'), 'vendor', 60)}
        <cd-input layout="row" data-field="usb" label=${tr('usbId')} maxlength="20" placeholder=${'0cf2:a1f0'} .value=${usbText}
          help=${tr('usbIdHelp')}
          @input=${(e) => { usbText = e.target.value ?? ''; d.usb = parseUsbId(usbText) || { vid: '', pid: '' }; }}></cd-input>
        <cd-select layout="row" label=${tr('openedLike')} .options=${options} .value=${likeKey(d.like)}
          @change=${(e) => { d.like = parseUsbId(e.target.value) || d.like; }}></cd-select>
        <cd-input layout="row" label=${tr('id')} maxlength="64" ?disabled=${!!existing} .value=${d.id} help=${existing ? tr('fixedId') : tr('idHelp')}
          @input=${(e) => { d.id = (e.target.value ?? '').trim(); idTouched = true; }}></cd-input>
        <cd-form-row label=${tr('description')} control-id="rule-desc" .content=${html`<textarea id="rule-desc" rows="2" maxlength="600" .value=${d.description || ''}
          @input=${(e) => { d.description = e.target.value; }}></textarea>`}></cd-form-row>
        ${field(tr('author'), 'author', 80)}
      </cd-form>
      <div role="alert">${error ? html`<cd-note tone="bad" text=${error}></cd-note>` : ''}</div>
    </cd-stack>`,
    footer: html`${share}<cd-button label=${tr('cancel')} @click=${() => dlg.tryClose()}></cd-button>
      <cd-button label=${existing ? tr('save') : tr('saveNew')} busy-label=${tr('saving')} primary @click=${(e) => e.currentTarget.run(save)}></cd-button>`,
  });
  return dlg;
}
