// @ts-check
// Installing a driver or program from Settings › This PC and the PawnIO notice:
// what the dialog before it says, and which steps a running install shows. Pure
// (no DOM), so it is tested on its own. The service does the work
// (POST /api/system/install; "System" in docs/develop/api/system.md).

import { messages } from './i18n.js';

/**
 * How a dependency can be installed (its `install` in /api/system).
 * @typedef {{ method?: string, methods?: string[], package?: string, update?: boolean,
 *   version?: string | null, source?: string | null, prompt?: boolean }} Install
 */

/**
 * A dependency's install job (its `job`).
 * @typedef {{ state?: string, step?: string | null, method?: string | null,
 *   progress?: number | null, message?: string }} Job
 */

const t = messages('shell.installs', {
  // The steps of the maker's own installer, as the list names them.
  'step.downloading': 'Download',
  'step.checking': 'Check',
  'step.prompt': 'Windows prompt',
  'step.installing': 'Install',
  // The badge while one runs.
  'now.downloading': 'Downloading…',
  'now.checking': 'Checking…',
  'now.prompt': 'Waiting for you',
  'now.installing': 'Installing…',
  install: 'Install',
  update: 'Update',
  installTitle: 'Install {name}?',
  updateTitle: 'Update {name}?',
  wingetInstall: 'Candela runs winget, Windows’ package manager, to install {name} (package {package}) from the winget community repository.',
  wingetUpdate: 'Candela runs winget, Windows’ package manager, to update {name} (package {package}) from the winget community repository.',
  wingetChecks: 'winget checks the download against the package’s checksum before it runs it. Windows may ask for permission.',
  downloads: 'Candela downloads the maker’s own installer for {name}.',
  downloadsFrom: 'Candela downloads the maker’s own installer for {name} from {source}.',
  named: '{name} (version {version})',
  onlyIf: 'It runs it only if it is exactly the file Candela expects: the same size and SHA-256, and a valid signature from the maker.',
  asks: 'Windows asks for permission before it runs.',
  orWinget: 'If the download fails, Candela uses winget, Windows’ package manager, instead.',
  installing: 'Installing {name}: downloading its installer',
  updating: 'Updating {name}: downloading its installer',
  asksOnce: 'Windows asks for permission once it is checked',
  installingWinget: 'Installing {name} with winget… Windows may ask for permission',
  updatingWinget: 'Updating {name} with winget… Windows may ask for permission',
});

/**
 * The dialog before an install: what Candela will do, in plain words.
 * @param {{ name: string, install?: Install | null }} d  a dependency
 * @returns {{ title: string, message: string, confirm: string }}
 */
export function installDialog(d) {
  const how = d.install || {};
  const title = t(how.update ? 'updateTitle' : 'installTitle', { name: d.name });
  const confirm = t(how.update ? 'update' : 'install');
  if (how.method !== 'direct') {
    return { title, message: `${t(how.update ? 'wingetUpdate' : 'wingetInstall', { name: d.name, package: how.package || '?' })} ${t('wingetChecks')}`, confirm };
  }
  const name = how.version ? t('named', { name: d.name, version: how.version }) : d.name;
  const parts = [how.source ? t('downloadsFrom', { name, source: how.source }) : t('downloads', { name }), t('onlyIf')];
  if (how.prompt) parts.push(t('asks'));
  if ((how.methods || []).includes('winget')) parts.push(t('orWinget'));
  return { title, message: parts.join(' '), confirm };
}

/**
 * The steps of a running install with the maker's own installer, in order, each
 * done, under way or still to come. None for winget, which takes its own.
 * @param {Install | null | undefined} how  the dependency's install
 * @param {Job | null | undefined} job
 * @returns {{ key: string, label: string, state: 'done' | 'now' | 'next' }[]}
 */
export function jobSteps(how, job) {
  if (job?.state !== 'running' || job.method !== 'direct') return [];
  const prompt = how?.prompt === true || job.step === 'prompt';
  const keys = ['downloading', 'checking', ...(prompt ? ['prompt'] : []), 'installing'];
  const at = keys.indexOf(job.step || '');
  return keys.map((key, i) => ({
    key,
    label: t(/** @type {any} */ (`step.${key}`)),
    state: at < 0 || i > at ? 'next' : i < at ? 'done' : 'now',
  }));
}

/**
 * How far the download is (0 to 1) while it runs; null otherwise.
 * @param {Job | null | undefined} job
 * @returns {number | null}
 */
export function jobProgress(job) {
  if (job?.state !== 'running' || job.step !== 'downloading' || typeof job.progress !== 'number') return null;
  return Math.min(1, Math.max(0, job.progress));
}

/**
 * The short word for the row's badge while an install runs.
 * @param {Job | null | undefined} job
 * @returns {string}
 */
export function jobBadge(job) {
  switch (job?.step) {
    case 'downloading': return t('now.downloading');
    case 'checking': return t('now.checking');
    case 'prompt': return t('now.prompt');
    default: return t('now.installing');
  }
}

/**
 * The toast when an install starts.
 * @param {{ name: string, install?: Install | null }} d
 * @returns {string}
 */
export function startedText(d) {
  const how = d.install || {};
  if (how.method !== 'direct') return t(how.update ? 'updatingWinget' : 'installingWinget', { name: d.name });
  const said = t(how.update ? 'updating' : 'installing', { name: d.name });
  return how.prompt ? `${said}. ${t('asksOnce')}` : said;
}
