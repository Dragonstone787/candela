// @ts-check
// The demo's pages and what it answers, for the tests that go through all of them
// (demo.test.js, translated.test.js).

import { readFileSync } from 'node:fs';
import { WEB } from './harness.js';

const api = JSON.parse(readFileSync(`${WEB}demo/data/api.json`, 'utf8'));
/** What an answer of the recording says. @param {string} path */
export const answer = (path) => (api[path].file ? JSON.parse(readFileSync(`${WEB}demo/data/${api[path].file}`, 'utf8')) : api[path].is);
const ids = (/** @type {any[]} */ list) => list.map((x) => encodeURIComponent(x.id));

/** Every page the website has (js/main.js), and the views of the things the demo has. */
export const PAGES = [
  '',
  ...[...readFileSync(`${WEB}js/main.js`, 'utf8').matchAll(/registerPage\('([\w-]+)'/g)].map((m) => m[1]),
  ...ids(answer('/api/dashboards').dashboards).map((id) => `home/${id}`),
  ...[...ids(answer('/api/devices')), ...ids(answer('/api/lcds')), 'group:memory'].map((id) => `devices/${id}`),
  ...ids(answer('/api/gpu').gpus).flatMap((id) => [...['', '/tuning', '/manual', '/presets', '/start'].map((tab) => `performance/${id}${tab}`), `gpu-test/${id}`]),
  ...ids(answer('/api/games').games).map((id) => `games/${id}`),
  'keyboard/games', ...ids(answer('/api/games/keys').games).map((id) => `keyboard/games/${id}`),
  ...answer('/api/profiles').profiles.map((/** @type {string} */ p) => `profiles/profile/${p}`),
  ...ids(answer('/api/modules').modules).map((id) => `modules/${id}`),
  'lighting/layout', 'cooling/curves', 'cooling/safety', 'monitor/calculated', 'monitor/alerts', 'monitor/cards', 'audio/profiles', 'audio/lighting',
  ...['general', 'appearance', 'pc', 'connections', 'updates', 'expert', 'about'].map((c) => `settings/${c}`),
];
