// @ts-check
// The panel firmware dialogs' downloads (`/api/lcd/firmware/downloads`): the
// words for what a download contacts, how far it is and why it failed (no DOM).

import { fmtFixed, listText } from './format.js';
import { messages } from './i18n.js';

const tr = messages('screens.downloads', {
  mb: '{n} MB',
  github: 'GitHub’s download servers',
  'stage.asking': 'Asking GitHub for the latest release',
  'stage.checking': 'Checking the download',
  'stage.patching': 'Patching with X870E-LCD-Tool',
  'stage.verifying': 'Checking the patched file',
  'stage.downloading': 'Downloading',
  progress: '{done} of {all}',
  'problem.offline': 'Not downloaded: no connection.',
  'problem.noAsset': 'Nothing to download for this PC.',
  'problem.mismatch': 'The checksum didn’t match: the file was deleted and nothing was flashed.',
  'problem.noChecksum': 'Not downloaded: no published checksum.',
  'problem.refused': 'Not downloaded: an unexpected server.',
  'problem.tooLarge': 'Not downloaded: the file is too large.',
  'problem.noPatcher': 'This Candela can’t make the streaming firmware itself.',
  'problem.patcher': 'The patcher didn’t make the streaming firmware: nothing was flashed.',
  'problem.other': 'Not downloaded.',
  preRelease: '{version} (pre-release)',
  kb: '{n} kB',
  contacts: 'Contacts {list}.',
});

/** The community project's releases page (the link next to the button). */
export const TOOL_RELEASES = 'https://github.com/FireRat666/X870E-LCD-Tool/releases';
/** Its issue about the X870E Glacial's panel. */
export const GLACIAL_ISSUE = 'https://github.com/FireRat666/X870E-LCD-Tool/issues/3';

/** Whether a screen of `GET /api/lcds` is the X870E Glacial's panel (`0b05:1d93`). @param {any} l */
export function isGlacialPanel(l) {
  return String(l?.id || '').toLowerCase().startsWith('asus_rog_lcd:0b05:1d93:');
}

/** Megabytes with one decimal ("1.1 MB"), kilobytes under one. @param {number} bytes */
export function sizeText(bytes) {
  const n = Number(bytes) || 0;
  if (n < 1e6) return tr('kb', { n: Math.max(0, Math.round(n / 1e3)) });
  return tr('mb', { n: fmtFixed(n / 1e6) });
}

/**
 * What a download contacts, in one line: "Contacts dlcdnets.asus.com." GitHub's
 * download servers are named as such.
 * @param {string[] | undefined} hosts
 */
export function contactsText(hosts) {
  const list = Array.isArray(hosts) ? hosts.filter((x) => typeof x === 'string' && x) : [];
  if (!list.length) return '';
  const github = list.filter((x) => x.endsWith('githubusercontent.com'));
  const named = list.filter((x) => !x.endsWith('githubusercontent.com'));
  const parts = [...named, ...(github.length ? [tr('github')] : [])];
  return tr('contacts', { list: listText(parts) });
}

/** How far a running download is, for its progress bar. @param {any} job */
export function progressOf(job) {
  const received = Number(job?.received) || 0;
  const total = Number(job?.total) || 0;
  const label = job?.stage === 'asking' ? tr('stage.asking')
    : job?.stage === 'checking' ? tr('stage.checking')
      : job?.stage === 'patching' ? tr('stage.patching')
        : job?.stage === 'verifying' ? tr('stage.verifying')
          : tr('stage.downloading');
  return {
    label,
    value: total > 0 && job?.stage !== 'asking' ? Math.min(received, total) : null,
    max: total > 0 ? total : 1,
    detail: total > 0 ? tr('progress', { done: sizeText(received), all: sizeText(total) }) : received > 0 ? sizeText(received) : '',
  };
}

/** The first words of a failure, by its kind. @param {string | null | undefined} problem */
export function problemTitle(problem) {
  switch (problem) {
    case 'offline': return tr('problem.offline');
    case 'no_asset': return tr('problem.noAsset');
    case 'mismatch': return tr('problem.mismatch');
    case 'no_checksum': return tr('problem.noChecksum');
    case 'refused': return tr('problem.refused');
    case 'too_large': return tr('problem.tooLarge');
    case 'no_patcher': return tr('problem.noPatcher');
    case 'patcher': return tr('problem.patcher');
    default: return tr('problem.other');
  }
}

/** The release's version as shown: "v0.1.1-RC2 (pre-release)". @param {any} job */
export function versionText(job) {
  const v = String(job?.version || '');
  if (!v) return '';
  return job?.prerelease ? tr('preRelease', { version: v }) : v;
}
