// @ts-check
// Settings › Updates › Other versions: every version that can be installed over this
// one, older ones too (`GET /api/update/versions`). Going back asks first: it says
// what is known to be wrong with that version, and offers the settings of the backup
// made with it.

import { html, nothing, repeat } from '../../base/lit.js';
import { api, LONG_TIMEOUT } from '../../lib/api.js';
import { formatDate, messages } from '../../lib/i18n.js';
import { isObj } from '../../lib/util.js';
import { openReleaseNotes } from '../../updates.js';
import { confirmDialog } from '../../kit/dialog.js';
import '../../kit/button.js';
import '../../kit/checkbox.js';
import '../../kit/display.js';
import '../../kit/list.js';
import { status } from '../../state.js';
import { madeWhen } from './backup-words.js';
import { opener, row } from './board.js';
import { Source } from './source.js';
import { here } from './store.js';
import { BUSY, install, updater } from './updates.js';

const t = messages('settings.updateVersions', {
  versions: 'Other versions',
  help: 'If a new version breaks something, go back to one that worked. Candela then stays on it until you update again.',
  choose: 'Choose…',
  loading: 'Asking GitHub…',
  couldnt: 'Couldn’t list the versions: {why}',
  none: 'No other versions',
  running: 'Running',
  beta: 'Beta',
  news: 'What’s new',
  newsIn: 'What’s new in {v}',
  install: 'Install',
  installOf: 'Install {v}',
  back: 'Go back',
  backTo: 'Go back to {v}',
  ask: 'Go back to Candela {v}?',
  askText: 'Candela restarts and stays on this version until you update again.',
  hotkeys: 'Hotkeys have to be set again in that version.',
  settings: 'With the settings from {when}',
  couldntInstall: 'Couldn’t install {v}',
  faults: { one: '1 known fault', other: '{n} known faults' },
  'problem.gpu_tuning': 'Automatic GPU tuning can freeze the PC: don’t use it in this version',
  'problem.wireless_fans': 'Lian Li wireless fans can stand still',
});

/** The versions to choose from. */
export const versions = new Source(() => api.get('/api/update/versions', { timeout: LONG_TIMEOUT }));

/** @typedef {{ version: string, name?: string, published_at?: string | null, prerelease?: boolean, older?: boolean, problems?: string[], settings_from?: number | null }} Entry */

/** The last version that keeps hotkeys its own way: going back to it or one before, they are set again. */
const OLD_HOTKEYS = '0.2.0-beta.2';

/**
 * Whether version `a` is `b` or older: `0.2.0-beta.2` comes before `0.2.0-beta.10` and
 * `0.2.0`. `false` for what isn't a version.
 * @param {string} a @param {string} b
 */
export function atMost(a, b) {
  const parse = (/** @type {string} */ v) => {
    const m = /^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?$/.exec(v.trim());
    return m ? { core: [Number(m[1]), Number(m[2]), Number(m[3])], pre: m[4] ? m[4].split('.') : [] } : null;
  };
  const x = parse(a);
  const y = parse(b);
  if (!x || !y) return false;
  for (let i = 0; i < 3; i++) if (x.core[i] !== y.core[i]) return x.core[i] < y.core[i];
  // A release comes after its pre-releases.
  if (!x.pre.length || !y.pre.length) return !x.pre.length ? !y.pre.length : true;
  for (let i = 0; i < Math.max(x.pre.length, y.pre.length); i++) {
    const [p, q] = [x.pre[i], y.pre[i]];
    if (p === undefined) return true;
    if (q === undefined) return false;
    if (p === q) continue;
    const [m, n] = [Number(p), Number(q)];
    const numbers = /^\d+$/.test(p) && /^\d+$/.test(q);
    return numbers ? m < n : /^\d+$/.test(p) || (!/^\d+$/.test(q) && p < q);
  }
  return true;
}

/** What is known to be wrong with a version; a fault this page has no words for by its name. @param {Entry} e */
const problemsOf = (e) => (e.problems ?? []).map((p) => (Object.hasOwn(PROBLEMS, p) ? t(PROBLEMS[p]) : p));
/** @type {Record<string, 'problem.gpu_tuning' | 'problem.wireless_fans'>} */
const PROBLEMS = { gpu_tuning: 'problem.gpu_tuning', wireless_fans: 'problem.wireless_fans' };

/** @param {Entry} v @param {Event} e */
async function choose(v, e) {
  const button = /** @type {any} */ (e.currentTarget);
  let settings = false;
  if (v.older) {
    const problems = problemsOf(v);
    const ok = await confirmDialog({
      heading: t('ask', { v: v.version }), message: t('askText'), confirm: t('back'), danger: false,
      details: html`${problems.length ? html`<cd-note tone="warn" heading=${t('faults', { n: problems.length })} text=${`${problems.join('. ')}.`}></cd-note>` : nothing}
        ${atMost(v.version, OLD_HOTKEYS) ? html`<cd-note data-role="hotkeys" text=${t('hotkeys')}></cd-note>` : nothing}
        ${v.settings_from ? html`<cd-checkbox label=${t('settings', { when: madeWhen({ made_s: v.settings_from }) })}
          @change=${(/** @type {Event} */ ev) => { settings = /** @type {any} */ (ev.currentTarget).checked; }}></cd-checkbox>` : nothing}`,
    });
    if (!ok) return;
  }
  await install(button, { version: v.version, ...(settings ? { settings } : {}) }, t('couldntInstall', { v: v.version }));
}

export const versionsRow = () => row({
  id: 'versions', heading: t('versions'), help: t('help'), anywhere: true,
  content: opener('#/settings/updates/versions', t('versions'), t('choose')),
});

/** @param {Entry} v @param {string} current */
function item(v, current) {
  const running = v.version === current;
  const st = updater.value;
  const off = !here() || BUSY.includes(st?.state) || (st?.needs_admin === true && status.value?.platform !== 'windows');
  const date = v.published_at ? formatDate(new Date(v.published_at), { year: 'numeric', month: 'short', day: 'numeric' }) : '';
  return html`<cd-item data-version=${v.version} heading=${v.version} description=${[date, v.prerelease ? t('beta') : ''].filter(Boolean).join(' · ')}
    status=${v.problems?.length ? t('faults', { n: v.problems.length }) : ''} title=${problemsOf(v).join('\n')} tone=${v.problems?.length ? 'warn' : ''} ?selected=${running}
    .after=${html`<span class="settings-line">
      <cd-button small ghost label=${t('news')} full-label=${t('newsIn', { v: v.version })} @click=${() => openReleaseNotes({ version: v.version })}></cd-button>
      ${running ? html`<cd-badge tone="ok">${t('running')}</cd-badge>`
    : html`<cd-button small label=${t(v.older ? 'back' : 'install')} full-label=${t(v.older ? 'backTo' : 'installOf', { v: v.version })} ?disabled=${off}
          @click=${(/** @type {Event} */ e) => choose(v, e)}></cd-button>`}</span>`}></cd-item>`;
}

/** The side sheet: the versions, newest first. */
export function versionsSheet() {
  const l = versions.value;
  const failed = versions.failed.value;
  if (!l) {
    return failed ? html`<cd-note tone=${versions.refused.value ? '' : 'bad'} text=${versions.refused.value ? failed : t('couldnt', { why: failed })}></cd-note>`
      : html`<p class="settings-muted" role="status">${t('loading')}</p>`;
  }
  const list = /** @type {Entry[]} */ (Array.isArray(l.versions) ? l.versions.filter(isObj) : []);
  if (!list.length) return html`<p class="settings-muted">${t('none')}</p>`;
  return html`<cd-list data-role="versions" label=${t('versions')}>${repeat(list, (v) => v.version, (v) => item(v, String(l.current)))}</cd-list>`;
}
