// The user guide's pictures of screens, sound, games, profiles and Candela's own
// pages (docs/images/guide/). scripts/docs-pictures.mjs takes them, with the others.

import { mkdir, writeFile } from 'node:fs/promises';
import { join } from 'node:path';

/** What the demo's games are: Steam's id, the folder and the program. */
const GAMES = [
  [730, 'Counter-Strike 2', 'Counter-Strike Global Offensive', 'cs2.exe'],
  [236390, 'War Thunder', 'War Thunder', 'aces.exe'],
  [252950, 'Rocket League', 'rocketleague', 'RocketLeague.exe'],
  [1145360, 'Hades', 'Hades', 'Hades.exe'],
  [413150, 'Stardew Valley', 'Stardew Valley', 'Stardew.exe'],
  [620, 'Portal 2', 'Portal 2', 'portal2.exe'],
];

/**
 * A pretend Steam library in the home folder Candela gets for the pictures, so the
 * Games page shows these games and none of this computer's.
 * @param {string} home
 */
export async function pretendSteam(home) {
  const steam = join(home, '.steam/steam');
  const apps = join(steam, 'steamapps');
  await mkdir(apps, { recursive: true });
  const ids = GAMES.map(([id]) => `\t\t\t"${id}"\t\t"1000"\n`).join('');
  await writeFile(join(apps, 'libraryfolders.vdf'), `"libraryfolders"\n{\n\t"0"\n\t{\n\t\t"path"\t\t"${steam}"\n\t\t"apps"\n\t\t{\n${ids}\t\t}\n\t}\n}\n`);
  for (const [id, name, folder, program] of GAMES) {
    await writeFile(join(apps, `appmanifest_${id}.acf`), `"AppState"\n{\n\t"appid"\t\t"${id}"\n\t"name"\t\t"${name}"\n\t"StateFlags"\t\t"4"\n\t"installdir"\t\t"${folder}"\n}\n`);
    await mkdir(join(apps, 'common', String(folder)), { recursive: true });
    await writeFile(join(apps, 'common', String(folder), String(program)), '');
  }
}

/**
 * Part of the page, `height` high: `what`, or the page without the side navigation.
 * `from` is where it starts: a height, or something on the page; `aside` is what
 * shows to its left and right.
 */
const part = (/** @type {string | number} */ from, /** @type {number} */ height, what = 'main', aside = 0) => async (/** @type {any} */ page) => {
  // Neither a message that comes and goes nor what the mouse points at is part of the picture.
  await page.evaluate(() => { const said = document.getElementById('toasts'); if (said) said.style.display = 'none'; });
  await page.mouse.move(0, 0);
  const box = await page.locator(what).first().boundingBox();
  const y = typeof from === 'number' ? from : (await page.locator(from).first().boundingBox()).y - 22;
  return { x: box.x - aside, y, width: box.width + 2 * aside, height };
};

const solid = (/** @type {string} */ color) => ({ layers: [{ name: 'Colour', enabled: true, effect: { type: 'solid', color }, blend: 'normal', opacity: 1, devices: null }], reactions: [] });
const press = (/** @type {any} */ page, /** @type {string | RegExp} */ name) => page.getByRole('button', { name, exact: true }).first().click();

/** Readings for the pictures: this computer's own stay out of them. */
const PROCESSOR = { 'cpu.temp': 54, 'cpu.load': 31, 'mem.load': 44 };

/**
 * In this order: `after` names the pictures whose steps one builds on.
 * @type {{ name: string, after: string[], width: number, height: number, go: (c: any) => Promise<void>, clip?: string, rect?: (page: any) => Promise<{x: number, y: number, width: number, height: number}> }[]}
 */
export const pictures = [
  {
    // docs/guide/screens.md
    name: 'guide/screen', after: [], width: 1560, height: 900, rect: part('cd-device-detail', 600, 'cd-device-detail', 16),
    go: async ({ page, api, open }) => {
      // The demo has no processor of its own.
      await api('POST', '/api/signals', PROCESSOR);
      await open('devices/virtual%3Aaio/screen');
      await page.getByText('Two gauges').first().waitFor();
    },
  },
  {
    // docs/guide/on-screen-display.md. Only Windows has a frame rate to show: a made-up one stands in for it.
    name: 'guide/osd', after: [], width: 1250, height: 800, rect: part(84, 640),
    go: async ({ page, api, open }) => {
      await api('POST', '/api/signals', { ...PROCESSOR, 'demo.fps': 144 });
      await page.evaluate(async () => {
        const { layers } = (await (await fetch('/api/osd')).json()).settings;
        const main = layers.find((/** @type {any} */ l) => l.id === 'main');
        main.metrics = [{ signal: 'demo.fps', label: 'FPS', unit: '', decimals: 0 },
          ...main.metrics.filter((/** @type {any} */ m) => m !== 'fps' && m !== 'frame_time')];
        await fetch('/api/osd', { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ layers }) });
      });
      await open('osd');
      await page.getByText('GPU temperature').first().waitFor();
    },
  },
  {
    // docs/guide/audio.md: the module, Candela's plugin on the microphone, a preset.
    name: 'guide/microphone', after: [], width: 1100, height: 1000, rect: part(80, 676),
    go: async ({ page, open }) => {
      await open('audio');
      await press(page, 'Turn on the Audio effects module');
      await press(page, 'Settings of Microphone (USB Audio Device)');
      await press(page, 'Use on this device');
      await page.locator('#setting-afx-enabled input').check({ force: true });
      await page.locator('label:has(input[value="clean_voice"])').first().click();
      await page.waitForTimeout(1500);
    },
  },
  {
    name: 'guide/audio', after: ['guide/microphone'], width: 1100, height: 1000, rect: part(12, 640),
    go: async ({ page, open }) => {
      await press(page, 'Add Spotify to the stream mix');
      await page.getByLabel('Stream mix goes out of').selectOption({ label: 'Microphone (USB Audio Device)' });
      await page.waitForTimeout(1000);
      await open('home');
      await open('audio');
    },
  },
  {
    // docs/guide/games.md
    name: 'guide/game-lights', after: [], width: 1000, height: 1300, clip: '.grx',
    go: async ({ page, open }) => {
      await open('games');
      await press(page, 'Add Counter-Strike 2');
      await press(page, 'Create');
      await page.waitForTimeout(1000);
      await open('games/cs2');
      await page.click('.grx-pack[data-pack="recommended"]');
      await page.waitForTimeout(1000);
    },
  },
  {
    name: 'guide/games', after: [], width: 1100, height: 700, rect: part(20, 520),
    go: async ({ page, api, open }) => {
      await open('games');
      await page.getByText('Stardew Valley').first().waitFor();
    },
  },
  {
    // docs/guide/profiles.md
    name: 'guide/profiles', after: [], width: 1100, height: 900, rect: part(20, 440),
    go: async ({ page, api, open }) => {
      await api('PUT', '/api/profiles/Focus', solid('#ffb060'));
      await api('PUT', '/api/profiles/Gaming', solid('#ff2040'));
      await api('PUT', '/api/profiles/Movie%20night', solid('#3010a0'));
      await open('profiles');
      await press(page, 'Add rule');
      await page.getByLabel('Rule 1: program').fill('cs2.exe');
      await page.keyboard.press('Tab');
      await page.getByLabel('Rule 1: profile').selectOption({ label: 'Gaming' });
      await press(page, 'Done');
      await page.waitForTimeout(800);
    },
  },
  {
    // docs/guide/change-keys.md
    name: 'guide/keyboard', after: [], width: 1100, height: 900, rect: part(84, 420),
    go: async ({ page, open }) => {
      await open('keyboard/keys');
      await press(page, 'Caps Lock');
      await page.getByText('Swap with another key…').waitFor();
    },
  },
  {
    // docs/guide/modules.md
    name: 'guide/modules', after: [], width: 1100, height: 900, rect: part(20, 440),
    go: async ({ page, open }) => {
      await open('modules');
      await page.getByPlaceholder('Device, brand or USB id').first().fill('Kraken 2023');
      await page.waitForTimeout(800);
    },
  },
  {
    // docs/guide/appearance.md
    name: 'guide/appearance', after: [], width: 1100, height: 1000, rect: part(140, 712),
    go: async ({ open }) => open('settings/appearance'),
  },
  {
    // docs/guide/settings-and-backup.md: a backup, then some changes, then the choice of what comes back.
    name: 'guide/backup', after: ['guide/profiles'], width: 1100, height: 960, rect: part('dialog[data-part="sheet"] input[type="checkbox"]', 520, 'dialog[data-part="sheet"]'),
    go: async ({ page, api, open }) => {
      await open('settings/general');
      await press(page, 'Back up now');
      await page.waitForTimeout(1200);
      await api('DELETE', '/api/profiles/Focus');
      await open('settings/general/setup-backups');
      await page.getByRole('button', { name: /^Restore…/ }).first().click();
      await page.getByText('In the file:').first().waitFor();
    },
  },
];
