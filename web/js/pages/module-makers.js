// @ts-check
// Manufacturers' own packages (`GET /api/makers`, docs/develop/api/makers.md): their
// cells on the Modules page, the sheet of one (`#/modules/maker/<id>`), the sheet that
// adds one (`#/modules/add`), and their rows in Settings › Updates.
//
// A package is looked at before it is added: who made it, what it drives and what it
// may send. The same shows in its sheet later. A newer version that may do more than
// the installed one is asked about before it is installed.

import { CdElement, icon } from '../base/element.js';
import { html, live, nothing, repeat } from '../base/lit.js';
import { api, deviceHref, emit, loadDevices, LONG_TIMEOUT, reportError } from '../core.js';
import { onThisPc } from '../shell.js';
import { enc, isObj, num } from '../lib/util.js';
import { formatDate, formatList, language, messages } from '../lib/i18n.js';
import { forgetMakersWords } from '../language.js';
import { sentenceCase } from '../lib/format.js';
import { modulesHref } from '../lib/hardware.js';
import { openReleaseNotes } from '../updates.js';
import { Source } from './settings/source.js';
import { confirmDialog } from '../kit/dialog.js';
import { toast } from '../kit/toast.js';
import { actions } from '../kit/menu.js';
import '../kit/button.js';
import '../kit/display.js';
import '../kit/file-drop.js';
import '../kit/help.js';
import '../kit/input.js';
import '../kit/list.js';
import '../kit/switch.js';

/** The words it shows, in one place for translations. */
const t = messages('modules.makers', {
  title: 'From manufacturers',
  about: 'About manufacturers’ packages',
  help: 'A manufacturer can support its own devices with a package from its own repository. Its code runs closed off: it reaches only the devices the package names, with the messages it lists.',
  onlyHere: 'Only on the PC Candela runs on',
  verified: 'Verified',
  notVerified: 'Not verified',
  verifiedUntil: 'Verified until {date}',
  verifiedUntilHelp: 'Its entry on Candela’s public list ended on {date}. It stays verified, as it was installed before; a version installed later isn’t.',
  verifiedHelp: 'Candela’s public list says that this package is signed with the manufacturer’s own key.',
  notVerifiedHelp: 'Nobody checked who made this package. Its fans and pumps run only with experimental drivers on.',
  keyHelp: 'Every new version has to be signed with the same key: {key}.',
  // Its state.
  off: 'Off',
  on: 'On',
  idle: 'On, nothing connected',
  stopped: 'Doesn’t run',
  ready: '{v} ready',
  forYours: 'For a device you have',
  // Adding.
  add: 'Add',
  addPackage: 'Add package',
  addTitle: 'Add a manufacturer’s package',
  repository: 'Repository on GitHub',
  repositoryExample: 'github.com/example/candela',
  show: 'Show',
  orFile: 'Open a .candela-maker file',
  another: 'Another one',
  nobody: 'Nobody checked who made this.',
  nobodyText: 'Add it only if the address is from the manufacturer’s own website. Candela can’t notice a message that sets a fan without saying so.',
  listError: 'The list of manufacturers couldn’t be loaded, so an entry or a warning about this package may be missing.',
  added: '{name} is added',
  replaceIt: 'Install {v}',
  // The package.
  open: 'Open',
  openOf: 'Open {name}',
  more: 'More for {name}',
  website: 'Website',
  support: 'Support',
  source: 'Repository',
  fromFile: 'From a file',
  devices: 'Devices',
  onThisPc: 'On this PC',
  replaces: 'Candela’s own driver leaves it to the package',
  waits: 'Runs only with experimental drivers on',
  likeOther: 'Like {name}, with Candela’s own driver',
  lowest: '{name}: at least {n} %',
  sends: 'What it may send',
  sendsHelp: 'Candela sends its devices nothing that isn’t on this list. {code} is what a message begins with.',
  stores: 'stored in the device',
  // Notes.
  fansOff: 'Its fans and pumps are left alone.',
  fansOffLink: 'Turn on experimental drivers',
  gaveUp: 'Version {v} kept crashing, so the one before is back.',
  wentBack: 'You went back from {v}. This version stays until you install another one.',
  asks: 'Version {v} may do more than this one, so it waits for you.',
  // Versions.
  version: 'Version',
  install: 'Install',
  installOf: 'Install {v}',
  back: 'Go back',
  backTo: 'Go back to {v}',
  moreVersion: 'More for {v}',
  news: 'What’s new',
  newsOf: '{name} {v}',
  later: 'Later',
  skip: 'Skip this version',
  offer: 'Offer it again',
  check: 'Check now',
  upToDate: 'Up to date',
  untilThen: 'Until {date}',
  skipped: 'Skipped',
  versions: 'Other versions',
  loading: 'Asking GitHub…',
  installed: 'Installed',
  beta: 'Beta',
  isInstalled: '{name} {v} is installed',
  withdrawn: 'Withdrawn: {why}',
  moreTitle: 'Install {name} {v}?',
  moreText: 'It may do more than the version you have:',
  moreName: 'It was called {name} so far',
  moreProduct: 'Drives another product: {name}',
  moreDriver: 'Drives {name} another way',
  moreUsb: 'Opens another device: {id}',
  moreMessage: 'Sends something new: {what}',
  moreLimit: 'A limit is gone: {what}',
  moreFan: 'Other limits for {name}',
  moreFirmware: 'Firmware updates for {name}: new, or done another way',
  // Removing.
  remove: 'Remove…',
  removeTitle: 'Remove {name}?',
  removeText: 'Its devices go back to Candela’s own driver, or to their own lighting and fans.',
  removeIt: 'Remove',
  removed: '{name} is removed',
  // What went wrong.
  failed: '{what}: {why}',
  couldntAdd: 'Couldn’t add it',
  couldntSwitch: 'Couldn’t switch {name}',
  couldntRemove: 'Couldn’t remove {name}',
  couldntInstall: 'Couldn’t install {v}',
  couldntCheck: 'Couldn’t look for a new version',
  couldntChoose: 'Couldn’t keep that',
});

/** `GET /api/makers`; a service without it gives none. */
export const makers = new Source(() => api.get('/api/makers').then((v) => (isObj(v) ? v : {})));

/** The added ones. @returns {any[]} */
export const addedMakers = () => (Array.isArray(makers.value?.makers) ? makers.value.makers : []);
/** Those of the public list whose devices are here, not added yet. @returns {any[]} */
const listedMakers = () => (Array.isArray(makers.value?.listed) ? makers.value.listed : []);
/** @param {string} id */
export const makerOf = (id) => addedMakers().find((m) => m.id === id) ?? null;
/** Whether the service knows packages at all. */
export const knowsMakers = () => makers.value !== undefined && !makers.failed.value;

/** @param {string} id */
const url = (id, part = '') => `/api/makers/${enc(id)}${part ? `/${part}` : ''}`;
/** An address of the package's, for a link. @param {unknown} u */
const link = (u) => (/^https:\/\//.test(String(u || '')) ? String(u) : '');
/** @param {string} href */
const visit = (href) => { window.open(href, '_blank', 'noopener,noreferrer'); };
/** @param {string} text @param {string} [tone] */
const state = (text, tone = '') => html`<span class=${`mb-state ${tone}`}>${text}</span>`;

/** Keeps the answer of a change; the devices may be others now. @param {any} v */
function took(v) {
  if (Array.isArray(v?.makers)) makers.set({ makers: v.makers, listed: v.listed });
  forgetMakersWords();
  loadDevices(true).catch(() => {});
  emit('update-changed'); // the navigation's dot (shell.js)
}

/* ─── What a package's owner does with it ─── */

/** @param {any} m @param {boolean} on */
async function turn(m, on) {
  try {
    took(await api.put(url(m.id), { on }, { timeout: LONG_TIMEOUT }));
  } catch (e) {
    reportError(e, t('couldntSwitch', { name: m.name }));
    makers.refresh();
  }
}

/** @param {any} m */
async function remove(m) {
  const ok = await confirmDialog({ heading: t('removeTitle', { name: m.name }), message: t('removeText'), confirm: t('removeIt'), danger: true });
  if (!ok) return;
  try {
    took(await api.del(url(m.id), { timeout: LONG_TIMEOUT }));
    toast(t('removed', { name: m.name }), { kind: 'ok' });
  } catch (e) {
    reportError(e, t('couldntRemove', { name: m.name }));
  }
}

/** What a version may do more, in words. @param {any[]} list */
const moreWords = (list) => list.map((x) => {
  switch (x?.kind) {
    case 'name': return t('moreName', { name: x.name });
    case 'product': return t('moreProduct', { name: x.name });
    case 'driver': return t('moreDriver', { name: x.name });
    case 'usb': return t('moreUsb', { id: x.id });
    case 'message': return t('moreMessage', { what: x.about || x.starts });
    case 'limit': return t('moreLimit', { what: x.about || x.starts });
    case 'fan': return t('moreFan', { name: x.name });
    case 'firmware': return t('moreFirmware', { name: x.name });
    default: return String(x?.kind ?? '');
  }
});
/** @param {any[]} list */
const moreList = (list) => html`<ul class="mk-more">${moreWords(list).map((w) => html`<li>${w}</li>`)}</ul>`;

/** Installs a version; one that may do more is asked about first. @param {any} button  busy meanwhile @param {any} m @param {string} v */
async function install(button, m, v) {
  const send = (/** @type {boolean} */ agreed) => api.post(url(m.id, 'install'), { version: v, ...(agreed ? { agreed } : {}) }, { timeout: LONG_TIMEOUT });
  await button.run(async () => {
    try {
      let r = await send(false);
      if (r?.asks?.length) {
        const ok = await confirmDialog({ heading: t('moreTitle', { name: m.name, v }), message: t('moreText'), details: moreList(r.asks), confirm: t('install'), danger: false });
        if (!ok) return;
        r = await send(true);
      }
      took(r);
      toast(t('isInstalled', { name: m.name, v }), { kind: 'ok' });
    } catch (e) {
      reportError(e, t('couldntInstall', { v }));
      makers.refresh();
    }
  });
}

/** @param {any} m @param {'later' | 'skip' | 'offer'} choice */
async function decide(m, choice) {
  try {
    took(await api.post(url(m.id, 'choice'), { version: m.available.version, choice }));
  } catch (e) {
    reportError(e, t('couldntChoose'));
  }
}

/** @param {any} m */
async function check(m) {
  try {
    took(await api.post(url(m.id, 'check'), undefined, { timeout: LONG_TIMEOUT }));
    if (!makerOf(m.id)?.available) toast(t('upToDate'), { kind: 'ok' });
  } catch (e) {
    reportError(e, t('couldntCheck'));
    makers.refresh();
  }
}

/* ─── Its state ─── */

/** The newer version that waits for the user, unless it was put off. @param {any} m */
const waits = (m) => (m.available && !m.choice ? String(m.available.version) : '');

/** One state in words. @param {any} m */
function stateOf(m) {
  if (m.stopped) return state(t('stopped'), 'warn');
  if (!m.on) return state(t('off'));
  if (waits(m)) return state(t('ready', { v: waits(m) }), 'new');
  return m.devices?.length ? state(formatList(m.devices.map((/** @type {any} */ d) => String(d.name))), 'ok') : state(t('idle'));
}

/** @param {any} m @param {boolean} [text]  with On or Off beside it */
function onSwitch(m, text = false) {
  const here = onThisPc();
  return html`<cd-switch hide-label label=${m.name} .text=${text ? t(m.on ? 'on' : 'off') : ''} .checked=${live(!!m.on)} ?disabled=${!here} title=${here ? nothing : t('onlyHere')}
    @change=${(/** @type {Event} */ e) => turn(m, /** @type {any} */ (e.currentTarget).checked)}></cd-switch>`;
}

/** Install for the version that is ready, and what else to do with it. @param {any} m */
function versionButtons(m) {
  const a = m.available;
  const off = !onThisPc();
  if (!a) {
    return m.repository ? html`<cd-button small label=${t('check')} ?disabled=${off}
      @click=${(/** @type {Event} */ e) => /** @type {any} */ (e.currentTarget).run(() => check(m))}></cd-button>` : nothing;
  }
  const kind = m.choice?.kind ?? '';
  /** @type {import('../kit/menu.js').MenuItem[]} */
  const more = [
    { label: t('news'), run: () => { openReleaseNotes(a, { heading: t('newsOf', { name: m.name, v: a.version }) }); } },
    ...(kind ? [] : [{ label: t('later'), run: () => decide(m, 'later') }]),
    ...(kind === 'skip' || kind === 'went_back' ? [] : [{ label: t('skip'), run: () => decide(m, 'skip') }]),
    ...(kind && kind !== 'went_back' ? [{ label: t('offer'), run: () => decide(m, 'offer') }] : []),
    { label: t('check'), run: () => check(m) },
  ];
  return html`<cd-button small ?primary=${!kind} label=${t('install')} full-label=${t('installOf', { v: a.version })} ?disabled=${off}
      @click=${(/** @type {Event} */ e) => install(e.currentTarget, m, a.version)}></cd-button>
    <cd-menu label=${t('moreVersion', { v: a.version })} placement="bottom-end" .items=${more}><cd-button small ghost icon-only icon="more" label=${t('moreVersion', { v: a.version })} ?disabled=${off}></cd-button></cd-menu>`;
}

/** What the user decided about the version that is available. @param {any} m */
function choiceBadge(m) {
  if (m.choice?.kind === 'skip') return html`<cd-badge>${t('skipped')}</cd-badge>`;
  if (m.choice?.kind !== 'later') return nothing;
  return html`<cd-badge>${t('untilThen', { date: formatDate(new Date(num(m.choice.until, 0) * 1000), { day: 'numeric', month: 'short' }) })}</cd-badge>`;
}

/** The version that is there, or that everything is up to date. @param {any} m */
const versionText = (m) => (m.available ? t('ready', { v: m.available.version }) : m.repository ? (m.checked_at ? t('upToDate') : '') : t('fromFile'));

/**
 * What a package says of itself, in the language on show when it has it: its own
 * translations only, by the whole text.
 * @param {any} p  a package as `GET /api/makers` has it @returns {(text: unknown) => string}
 */
const ownOf = (p) => (text) => {
  const its = p.texts?.[language()], english = String(text ?? '');
  return isObj(its) && Object.hasOwn(its, english) ? String(its[english]) : english;
};

/* ─── On the Modules page ─── */

/** The section of the page; nothing without packages and without devices for one. @param {string} open  the one whose sheet is open @param {(e: MouseEvent) => void} go */
export function makersSection(open, go) {
  const added = addedMakers();
  const listed = listedMakers();
  if (!added.length && !listed.length) return nothing;
  return html`<section class="mb-sec" data-part="makers" aria-label=${t('title')}>
    <div class="mb-sec-head"><h2>${t('title')}</h2><cd-help label=${t('about')} .text=${t('help')}></cd-help></div>
    <div class="mb-panel"><div class="mb-here-grid" role="list">
      ${repeat(listed, (m) => `l:${m.id}`, (m) => html`<div class="mb-here" role="listitem" data-listed=${m.id}>
        <span class="mb-glyph" aria-hidden="true">${icon('modules')}</span>
        <span class="mb-text"><span class="mb-name" title=${m.name}>${m.name}</span>${state(t('forYours'), 'warn')}</span>
        <span class="mb-act"><cd-button small label=${t('add')} href=${modulesHref({ add: String(m.repository) })} @click=${go}></cd-button></span>
      </div>`)}
      ${repeat(added, (m) => m.id, (m) => {
        const href = modulesHref({ maker: m.id });
        const web = link(m.website);
        const items = () => [
          { label: t('openOf', { name: m.name }), icon: 'modules', href },
          ...(web ? [{ label: t('website'), icon: 'external', run: () => visit(web) }] : []),
          { separator: /** @type {const} */ (true) },
          { label: t('remove'), icon: 'trash', disabled: !onThisPc(), run: () => remove(m) },
        ];
        return html`<div class=${open === m.id ? 'mb-here is-open' : 'mb-here'} role="listitem" data-maker=${m.id} ${actions({ name: m.name, items })}>
          <span class="mb-glyph" aria-hidden="true">${m.logo ? html`<img src=${m.logo} alt="">` : icon('modules')}</span>
          <span class="mb-text"><a class="mb-name" href=${href} title=${m.name} aria-current=${open === m.id ? 'true' : nothing} @click=${go}>${m.name}</a>${stateOf(m)}</span>
          <span class="mb-act">${onSwitch(m)}</span>
        </div>`;
      })}
    </div></div>
  </section>`;
}

/** The page's button that opens the sheet to add one; packages are added on the PC Candela runs on. @param {(e: MouseEvent) => void} go */
export const addButton = (go) => (knowsMakers() && onThisPc()
  ? html`<cd-button icon="plus" label=${t('addPackage')} full-label=${`${t('addPackage')}: ${t('title')}`} href=${modulesHref({ add: '' })} @click=${go}></cd-button>` : nothing);

/** What the search finds among them. @param {(texts: unknown[]) => boolean} hit */
export const makerHits = (hit) => addedMakers().filter((m) => hit([m.name, ...(m.products ?? []).flatMap((/** @type {any} */ p) => [p.name, ...p.usb])]));
export const makerState = stateOf;
export const addTitle = () => t('addTitle');

/* ─── A package: what it drives and what it may send ─── */

/** @param {any} p  a package as `GET /api/makers` has it */
function badge(p) {
  // Its entry ended, and it stays verified as it was installed before (`verified_until`).
  const until = p.verified && typeof p.verified_until === 'string' ? formatDate(new Date(`${p.verified_until}T00:00:00Z`), { year: 'numeric', month: 'short', day: 'numeric', timeZone: 'UTC' }) : '';
  const label = until ? t('verifiedUntil', { date: until }) : t(p.verified ? 'verified' : 'notVerified');
  const help = until ? t('verifiedUntilHelp', { date: until }) : t(p.verified ? 'verifiedHelp' : 'notVerifiedHelp');
  return html`<cd-badge tone=${p.verified ? 'ok' : 'warn'}>${label}</cd-badge>
    <cd-help label=${label} .text=${[help, t('keyHelp', { key: p.key })]}></cd-help>`;
}

/** @param {any} p */
function contents(p) {
  const own = ownOf(p);
  const products = Array.isArray(p.products) ? p.products : [];
  const sends = products.flatMap((/** @type {any} */ x) => x.messages ?? []);
  return html`
    ${products.length ? html`<section class="mbs-part" data-part="products" aria-label=${t('devices')}><h3>${t('devices')}</h3>
      <ul class="mk-products">${products.map((/** @type {any} */ x) => html`<li>${x.picture ? html`<img src=${x.picture} alt="" loading="lazy">` : nothing}
        <span class="mk-product"><span>${x.name}</span>${(x.usb ?? []).map((/** @type {string} */ id) => html`<code>${id}</code>`)}</span>
        ${x.like ? html`<span class="mk-sub">${t('likeOther', { name: x.like })}</span>` : nothing}
        ${x.replaces ? html`<span class="mk-sub">${t('replaces')}</span>` : nothing}
        ${x.waits ? html`<span class="mk-sub">${t('waits')}</span>` : nothing}
        ${x.fans?.length ? html`<span class="mk-sub">${x.fans.map((/** @type {any} */ f) => t('lowest', { name: own(f.name), n: f.lowest })).join(' · ')}</span>` : nothing}
        ${x.screens?.map((/** @type {any} */ s) => html`<span class="mk-sub">${own(s.name)}: ${s.width} × ${s.height}</span>`)}
      </li>`)}</ul></section>` : nothing}
    ${sends.length ? html`<section class="mbs-part" data-part="messages"><details class="mbs-fold"><summary>${icon('chev')}<span>${t('sends')}</span><span class="mbs-n">${sends.length}</span></summary>
      <p class="mbs-none">${t('sendsHelp', { code: '00 A0' })}</p>
      <ul class="mk-sends">${sends.map((/** @type {any} */ s) => html`<li><code>${s.starts}</code><span>${[sentenceCase(own(s.about || '')), s.stores ? t('stores') : ''].filter(Boolean).join(' · ')}</span></li>`)}</ul></details></section>` : nothing}`;
}

/* ─── The sheet of an added package ─── */

/** `<cd-maker .maker=${m}>`: `m` as `GET /api/makers` has it. */
class Maker extends CdElement {
  static properties = {
    maker: { attribute: false },
    versions: { state: true },
    failed: { state: true },
  };

  constructor() {
    super();
    /** @type {any} */
    this.maker = null;
    /** Its other versions, once they were asked for. @type {any[] | null} */
    this.versions = null;
    this.failed = '';
    /** What the versions were asked for with: another one is installed, or a look was made since. */
    this.asked = '';
  }

  get #stand() { return `${this.maker?.version} ${this.maker?.checked_at}`; }

  updated() {
    if (this.versions && this.asked !== this.#stand) this.#ask();
  }

  async #ask() {
    this.asked = this.#stand;
    this.failed = '';
    try {
      const r = await api.get(url(this.maker.id, 'versions'), { timeout: LONG_TIMEOUT });
      this.versions = Array.isArray(r?.versions) ? r.versions : [];
    } catch (e) {
      this.failed = /** @type {any} */ (e)?.message || String(e);
    }
  }

  /** @param {any} v */
  #version(v) {
    const m = this.maker;
    const is = v.version === m.version;
    const older = !!v.older && !is;
    const date = v.published_at ? formatDate(new Date(v.published_at), { year: 'numeric', month: 'short', day: 'numeric' }) : '';
    return html`<cd-item data-version=${v.version} heading=${v.version} description=${[date, v.prerelease ? t('beta') : ''].filter(Boolean).join(' · ')}
      status=${v.withdrawn ? t('withdrawn', { why: v.withdrawn }) : ''} tone=${v.withdrawn ? 'warn' : ''} ?selected=${is}
      .after=${html`<span class="settings-line">
        <cd-button small ghost label=${t('news')} full-label=${`${t('news')}: ${v.version}`} @click=${() => openReleaseNotes(v, { heading: t('newsOf', { name: m.name, v: v.version }) })}></cd-button>
        ${is ? html`<cd-badge tone="ok">${t('installed')}</cd-badge>`
      : html`<cd-button small label=${t(older ? 'back' : 'install')} full-label=${t(older ? 'backTo' : 'installOf', { v: v.version })} ?disabled=${!onThisPc() || !!v.withdrawn}
            @click=${(/** @type {Event} */ e) => install(e.currentTarget, m, v.version)}></cd-button>`}</span>`}></cd-item>`;
  }

  #notes() {
    const m = this.maker;
    const a = m.available;
    return html`
      ${m.stopped ? html`<cd-note tone="bad" text=${sentenceCase(String(m.stopped))}></cd-note>` : nothing}
      ${m.error ? html`<cd-note tone="warn" text=${sentenceCase(String(m.error))}></cd-note>` : nothing}
      ${m.gave_up ? html`<cd-note tone="warn" text=${t('gaveUp', { v: m.gave_up })}></cd-note>` : nothing}
      ${m.went_back_from ? html`<cd-note text=${t('wentBack', { v: m.went_back_from })}></cd-note>` : nothing}
      ${a?.more?.length && !m.choice ? html`<cd-note>${icon('info')}<div class="kit-note-text">${t('asks', { v: a.version })}${moreList(a.more)}</div></cd-note>` : nothing}
      ${m.fans_off && m.on && !m.stopped ? html`<cd-note tone="warn">${icon('warn')}<p class="kit-note-text">${t('fansOff')} <a href="#/modules/experimental">${t('fansOffLink')}</a></p></cd-note>` : nothing}`;
  }

  render() {
    const m = this.maker;
    if (!m) return nothing;
    const web = link(m.website);
    const help = link(m.support);
    const repo = m.repository ? `https://github.com/${m.repository}` : '';
    /** @type {import('../kit/menu.js').MenuItem[]} */
    const more = [
      ...(web ? [{ label: t('website'), icon: 'external', run: () => visit(web) }] : []),
      ...(help ? [{ label: t('support'), icon: 'external', run: () => visit(help) }] : []),
      ...(repo ? [{ label: t('source'), icon: 'external', run: () => visit(repo) }] : []),
      ...(web || help || repo ? [{ separator: /** @type {const} */ (true) }] : []),
      { label: t('remove'), icon: 'trash', disabled: !onThisPc(), run: () => remove(m) },
    ];
    return html`<div class="mbs">
      <div class="mbs-top">${onSwitch(m, true)}<span class="mbs-grow"></span>${badge(m)}
        <cd-menu label=${t('more', { name: m.name })} placement="bottom-end" .items=${more}><cd-button small ghost icon-only icon="more" label=${t('more', { name: m.name })}></cd-button></cd-menu></div>
      ${m.about ? html`<p class="mk-about">${ownOf(m)(m.about)}</p>` : nothing}
      <div class="mk-notes">${this.#notes()}</div>
      <section class="mbs-part" data-part="version" aria-label=${t('version')}>
        <div class="mk-version"><h3>${t('version')} ${m.version}</h3><span class="mk-sub" role="status">${versionText(m)}</span>${choiceBadge(m)}<span class="mbs-grow"></span>${versionButtons(m)}</div>
        ${m.repository ? html`<details class="mbs-fold" @toggle=${(/** @type {Event} */ e) => { if (/** @type {HTMLDetailsElement} */ (e.currentTarget).open) this.#ask(); }}>
          <summary>${icon('chev')}<span>${t('versions')}</span></summary>
          ${this.failed ? html`<cd-note tone="warn" text=${sentenceCase(this.failed)}></cd-note>`
    : !this.versions ? html`<p class="mbs-none" role="status">${t('loading')}</p>`
      : html`<cd-list label=${t('versions')}>${repeat(this.versions, (v) => v.version, (v) => this.#version(v))}</cd-list>`}
        </details>` : nothing}
      </section>
      ${m.devices?.length ? html`<section class="mbs-part" data-part="here" aria-label=${t('onThisPc')}><h3>${t('onThisPc')}</h3>
        <ul class="mb-items">${m.devices.map((/** @type {any} */ d) => html`<li class="mb-item is-single"><span class="mb-item-name" title=${d.name}>${d.name}</span>
          <span class="mb-item-act mk-act"><cd-button small ghost label=${t('open')} full-label=${t('openOf', { name: d.name })} href=${deviceHref(d.id)}></cd-button></span></li>`)}</ul></section>` : nothing}
      ${contents(m)}
    </div>`;
  }
}
customElements.define('cd-maker', Maker);

/* ─── The sheet that adds one ─── */

/** `<cd-maker-add repository="example/candela">`: `added` (detail: its id) once one is added. */
class MakerAdd extends CdElement {
  static properties = {
    repository: {},
    seen: { state: true },
    error: { state: true },
    looking: { state: true },
  };

  constructor() {
    super();
    /** From the address: only filled in, looked at with the button. */
    this.repository = '';
    /** The package that was looked at. @type {any} */
    this.seen = null;
    this.error = '';
    this.looking = false;
  }

  /** @param {() => Promise<any>} ask */
  async #look(ask) {
    if (this.looking) return;
    this.looking = true;
    this.error = '';
    try {
      this.seen = await ask();
    } catch (e) {
      this.error = sentenceCase(/** @type {any} */ (e)?.message || String(e));
    } finally {
      this.looking = false;
    }
    await this.updateComplete;
    /** @type {HTMLElement | null} */ (this.querySelector(this.seen ? '[data-role="add"] button' : 'cd-input input'))?.focus({ preventScroll: true });
  }

  #submit = (/** @type {Event} */ e) => {
    e.preventDefault();
    const text = this.repository.trim();
    if (text) this.#look(() => api.post('/api/makers/look', { repository: text }, { timeout: LONG_TIMEOUT }));
  };

  async #add() {
    const p = this.seen;
    try {
      const r = await api.post('/api/makers', { sha256: p.sha256 }, { timeout: LONG_TIMEOUT });
      took(r);
      toast(t(p.installed ? 'isInstalled' : 'added', { name: p.name, v: p.version }), { kind: 'ok' });
      emit('modules-changed', { id: `maker_${p.id}`, installed: true });
      this.dispatchEvent(new CustomEvent('added', { detail: r.id }));
    } catch (e) {
      this.error = t('failed', { what: t('couldntAdd'), why: /** @type {any} */ (e)?.message || String(e) });
    }
  }

  #form() {
    return html`<form class="mk-form" @submit=${this.#submit}>
      <cd-input label=${t('repository')} placeholder=${t('repositoryExample')} autocomplete="off" .value=${this.repository} ?disabled=${!onThisPc()}
        @input=${(/** @type {Event} */ e) => { this.repository = String(/** @type {any} */ (e.currentTarget).value ?? ''); }}></cd-input>
      <cd-button type="submit" primary label=${t('show')} ?busy=${this.looking} ?disabled=${!onThisPc() || !this.repository.trim()}></cd-button>
    </form>
    <cd-file-drop label=${t('orFile')} accept=".candela-maker" max-size=${16 << 20} ?disabled=${!onThisPc()}
      @change=${(/** @type {any} */ e) => {
        const zone = e.currentTarget;
        const file = zone.files?.[0];
        zone.files = [];
        if (file) this.#look(() => api.post('/api/makers/look_at_file', new Blob([file], { type: 'application/octet-stream' }), { timeout: LONG_TIMEOUT }));
      }}></cd-file-drop>`;
  }

  /** @param {any} p */
  #package(p) {
    return html`
      <div class="mk-head"><strong>${p.name}</strong><span class="mk-sub">${p.version}</span>${badge(p)}</div>
      ${p.about ? html`<p class="mk-about">${ownOf(p)(p.about)}</p>` : nothing}
      ${p.verified ? nothing : html`<cd-note tone="warn" heading=${t('nobody')} text=${t('nobodyText')}></cd-note>`}
      ${p.list_error ? html`<cd-note tone="warn" text=${t('listError')}></cd-note>` : nothing}
      ${p.more?.length ? html`<cd-note>${icon('info')}<div class="kit-note-text">${t('moreText')}${moreList(p.more)}</div></cd-note>` : nothing}
      ${contents(p)}
      <div class="mk-buttons"><cd-button data-role="add" primary label=${p.installed ? t('replaceIt', { v: p.version }) : t('add')} ?disabled=${p.installed === p.version}
          @click=${(/** @type {Event} */ e) => /** @type {any} */ (e.currentTarget).run(() => this.#add())}></cd-button>
        <cd-button ghost label=${t('another')} @click=${() => { this.seen = null; this.error = ''; }}></cd-button></div>`;
  }

  render() {
    return html`<div class="mbs mk-adding">${this.error ? html`<cd-note tone="bad" live text=${this.error}></cd-note>` : nothing}
      ${this.seen ? this.#package(this.seen) : this.#form()}</div>`;
  }
}
customElements.define('cd-maker-add', MakerAdd);

/* ─── In Settings › Updates ─── */

export const makersTitle = () => t('title');

/** A package's row there: its version, the next one, and its sheet on the Modules page. @param {any} m */
export function updateRow(m) {
  return html`<cd-setting-row dense id=${`setting-maker-${m.id}`} heading=${m.name}
    .content=${html`<span class="st-val grow" role="status">${waits(m) ? html`<i class="st-dot" data-tone="accent"></i>` : nothing}${m.available ? versionText(m) : [m.version, versionText(m)].filter(Boolean).join(' · ')}</span>
      ${choiceBadge(m)}${m.available ? versionButtons(m) : html`<cd-button small ghost label=${t('open')} full-label=${t('openOf', { name: m.name })} href=${modulesHref({ maker: m.id })}></cd-button>`}`}
    .below=${m.error ? html`<cd-note tone="warn" text=${sentenceCase(String(m.error))}></cd-note>` : null}></cd-setting-row>`;
}
