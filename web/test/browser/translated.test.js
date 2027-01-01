// Every text the website shows is translated: each page of the demo (demo-pages.js), and
// what its buttons open, in a German whose texts carry marks (marked.js). What has none is
// a name, a unit or a number, or it was forgotten: written into a page, or a text of the
// service that has no words yet. (That each message has its translation in every language,
// and none is only the English again, is test/i18n-catalogs.test.js.)
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { availableParallelism } from 'node:os';
import { MAKER_GAMES } from '../../demo/match.js';
import { answer, PAGES } from './demo-pages.js';
import { startDemo } from './demo-site.js';
import { firstWait, skipReason, until } from './harness.js';
import { markTranslations, textsOnPage, unmarked } from './marked.js';
import { WORDS } from '../../demo/words.js';

const skip = await skipReason();

/** How many pages each test has open at once: more than the processor has cores only makes them wait. */
const AT_ONCE = Math.min(8, availableParallelism());

/** The texts under `keys` in an answer of the demo, but in the parts of it that Candela says. @param {string} path @param {string[]} keys */
function named(path, ...keys) {
  /** @type {string[]} */
  const out = [];
  const look = (/** @type {any} */ x) => {
    if (Array.isArray(x)) x.forEach(look);
    else if (x && typeof x === 'object') for (const [k, v] of Object.entries(x)) {
      if (['zones', 'options', 'effects', 'metrics', 'presets', 'capabilities'].includes(k)) continue;
      if (keys.includes(k) && typeof v === 'string') out.push(v);
      else look(v);
    }
  };
  look(answer(path));
  return out;
}

/** Names of the made-up PC and what the visitor called things: they are the same in every language. */
const NAMES = [
  ...named('/api/devices', 'name', 'vendor', 'label', 'serial', 'firmware'), ...named('/api/lcds', 'name', 'vendor'),
  ...named('/api/supported', 'name', 'vendor'), ...named('/api/modules', 'name', 'vendor'), ...named('/api/netlights', 'name'),
  ...named('/api/gpu', 'name', 'place', 'slot', 'driver_version', 'id', 'subsystem'), ...named('/api/gpu-bench', 'name'), ...named('/api/parts', 'name'),
  ...named('/api/sensors', 'hardware', 'name'),
  // (Another program's names of its readings stay as it gives them.)
  ...answer('/api/sensors').readings.filter((/** @type {any} */ r) => r.id.startsWith('lhm/')).map((/** @type {any} */ r) => r.label),
  ...named('/api/fans', 'label'), ...answer('/api/fans').curves.map((/** @type {any} */ c) => c.name),
  ...named('/api/audio/devices', 'name', 'exe'), ...named('/api/displays', 'name'), ...named('/api/osd', 'name'),
  ...named('/api/games', 'name', 'exe'), ...named('/api/games/catalog', 'name', 'exe'), ...named('/api/programs', 'name', 'exe'),
  // (The demo's games that light through a maker's program, which it makes up rather than records.)
  ...MAKER_GAMES.map((g) => g.name),
  // (A game's own names of its actions and keys, as its file has them.)
  ...named('/api/games/keys', 'name'), ...answer('/api/games/keys').games.flatMap((/** @type {any} */ g) => named(`/api/games/keys/${g.id}`, 'name', 'other', 'from')),
  ...answer('/api/profiles').profiles, ...answer('/api/profiles').profiles.flatMap((/** @type {string} */ p) => named(`/api/profiles/${p}`, 'name')),
  ...named('/api/scene', 'name'), ...named('/api/themes', 'name', 'family', 'tag', 'theme_id'), ...named('/api/lcd/themes', 'name', 'label'), ...named('/api/dashboards', 'name', 'title'),
  // (The service says an alert's name in its own language.)
  ...named('/api/alerts', 'title'),
  ...named('/api/sounds', 'name'), ...answer('/api/processes').running.map((/** @type {string} */ exe) => exe.replace(/\.exe$/i, '')),
].filter((x) => /\p{L}{2}/u.test(x));

/** Products, protocols and files Candela names itself. */
const PRODUCTS = [
  'PawnIO', 'AMD GPU (overdrive)', 'ASUS Power Detector+', 'Power Detector+', 'NVML', 'WireView', 'NVIDIA', 'AMD', 'Home Assistant', 'homeassistant', 'homeassistant.local', 'OpenRGB', 'T3 Code', 'VS Code', 'Steam', 'Demo PC', 'English', 'Discord', 'L-Connect', 'iCUE',
  // (The made-up device of the demo's guide to recording one, capture/.)
  'Demo fan hub', 'Demo',
  // (Of a game's description: its ids, how it sends its data, and the numbers in it.)
  'my_game', 'http_poll', 'http_push', 'udp_json', 'udp_binary', 'tcp_json', 'file', 'script', ...['u16', 'i16', 'u32', 'i32', 'u64', 'i64', 'f32', 'f64'].flatMap((x) => [`${x}le`, `${x}be`]),
  // (What the demo's screens show.)
  'CPU LOAD', 'CPU TEMP', 'GPU LOAD', 'GPU TEMP', 'GPU POWER',
  // (Brands of modules, beside their devices' own: lib/brands.js.)
  'ASTRO', 'Clevo', 'Dell', 'Gainward', 'Galax', 'KFA2', 'Palit', 'Saitek', 'Tuxedo', 'VIRPIL',
];

const escaped = (/** @type {string} */ s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const word = (/** @type {string[]} */ list) => new RegExp(`(?<![\\p{L}\\p{N}])(?:${[...new Set(list)].sort((a, b) => b.length - a.length).map(escaped).join('|')})(?![\\p{L}\\p{N}])`, 'gu');
const OWN = word([...NAMES, ...PRODUCTS]);
/** An address, a file, a colour, a key of the number pad, a code to pair with, a USB id. */
const CODES = /https?:\/\/\S+|\b[\da-f]{4}:[\da-f]{4}\b|%\w+%\S*|\S*\.exe|#[\da-f]{6}\b|\b0x[\da-f]+|\bNum \d|\b\w+(?:[.:]\w+){4,}|\b\d+\.\d+\.\d+-beta\.\d+/gi;
/** Units, abbreviations and standards. */
const SIGNS = word([
  'rpm', 'RPM', 'MHz', 'GHz', 'kHz', 'Hz', 'mV', 'mA', 'kW', 'kWh', 'Wh', 'ms', 'min', 'fps', 'FPS', 'GB', 'MB', 'KB', 'kB', 'TB', 'GiB', 'MiB', 'KiB', 'GT', 'MT', 'dB', 'px', 'mm', 'cm', 'km', 'kt', 'dpi', 'DPI', 'Gbit', 'Mbit', 'bit',
  'CPU', 'GPU', 'RAM', 'VRAM', 'SSD', 'NVMe', 'HDR', 'SDR', 'USB', 'LED', 'LEDs', 'LCD', 'RGB', 'ARGB', 'IP', 'TDP', 'PWM', 'OSD', 'CSS', 'JSON', 'MQTT', 'GDDR6', 'GDDR6X', 'GDDR7',
]);
/** An alert's reading, which the demo says in the visitor's language with words of its own, as the service does. */
const SAID = new RegExp(Object.values(WORDS.de.alerts).map((t) => escaped(t).replace('\\{name\\}', '[^⟦⟧]+').replace(/\\\{\w+\\\}/g, '[\\d,]+(?: °C| A)?')).join('|'), 'gu');
/** What joins the parts of a list: Intl's words, not Candela's. */
const JOINS = word(['und', 'oder']);

/** Names cut short to fit, as the keys of a game's key map show them (“Accel…”). @param {string} text */
const uncut = (text) => text.replace(/(\p{L}+)…/gu, (all, start) => (NAMES.some((n) => n.startsWith(start)) ? ' ' : all));

/** The words of a text that no translation, no name and no sign accounts for. @param {string} text */
const left = (text) => uncut(unmarked(text).replace(/\s+/g, ' ')).replace(SAID, ' ').replace(OWN, ' ').replace(CODES, ' ').replace(SIGNS, ' ').replace(JOINS, ' ').trim();

describe('every text is translated', { skip, concurrency: 3 }, () => {
  /** @type {Awaited<ReturnType<typeof startDemo>>} */
  let h;
  before(async () => { h = await startDemo(); });
  after(async () => { await h?.close(); });

  /** @param {import('playwright-core').Page} page @param {string} hash */
  async function open(page, hash) {
    await page.goto('about:blank');
    await firstWait(page, async () => {
      await page.goto(`${h.url}#/${hash}`);
      await until(page, () => document.querySelector('.page:not([hidden]) h1, cd-page-header h1, .shell-title-text')?.textContent?.trim(), undefined, 15000);
    });
  }

  /** Keeps what a page shows that isn't translated. @param {import('playwright-core').Page} page @param {string} where @param {Map<string, string>} found */
  async function look(page, where, found) {
    for (const { text, at } of await page.evaluate(textsOnPage)) {
      if (/dz-stage > text$/.test(at)) continue; // (The designer draws what the screen does, and that writes days and months in English.)
      if (/log-scroll > table\.table (?:> tr\.fresh )?> div\.ev$/.test(at)) continue; // (An event's id as the game sends it, the same in every language.)
      if (/^aside\.demo-(?:bar|maker)|demo-app/.test(at) || /settings-translation|glib-chip|rx-badge|mx-avatar|pp-icon|game-ico|colour-sample|st-credits/.test(at) || (/st-legal/.test(at) && text.includes(' · ')) || text.includes('Nicht in der Demo')) continue; // (The demo's own words, a sentence for who reads only English, a program's initials, “Aa”, other projects' names and licences.)
      const rest = left(text);
      if (/\p{L}{2,}/u.test(rest) && !found.has(rest)) found.set(rest, `${where}, ${at}: “${text.trim().slice(0, 160)}”`);
    }
  }

  /** What a click opens: a dialog, a sheet, a menu, a popover. @param {import('playwright-core').Page} page */
  const opened = (page) => page.evaluate(() => {
    const open = (/** @type {Document | ShadowRoot} */ root) => [...root.querySelectorAll('*')].some((e) => (e.matches('dialog[open], [popover]:popover-open')) || (e.shadowRoot && open(e.shadowRoot)));
    return open(document);
  }).catch((/** @type {Error} */ e) => {
    // (The page loaded again meanwhile, as it does when a file of it didn't come: then nothing is open.)
    if (/Execution context was destroyed/.test(e.message)) return false;
    throw e;
  });

  test('in what the buttons open', async () => {
    const pages = PAGES.filter((p) => p !== 'kit' && !p.startsWith('modules/')), found = new Map();
    /** @type {Set<string>} */
    const done = new Set();
    let shown = 0;
    await Promise.all(Array.from({ length: AT_ONCE }, async () => {
      const { page, context } = await h.page({ language: 'de-DE' });
      await markTranslations(page, h.file);
      page.on('dialog', (d) => d.accept().catch(() => {})); // (Leaving with changes that aren't saved.)
      for (let hash; (hash = pages.shift()) !== undefined;) {
        await open(page, hash);
        await page.waitForTimeout(300);
        const buttons = page.locator('.page:not([hidden]) button:visible:not([disabled])');
        // Each only once, wherever it is.
        const names = await buttons.evaluateAll((all) => all.map((b) => `${b.className} ${b.closest('[data-part]')?.getAttribute('data-part') ?? ''} ${b.getAttribute('aria-label') ?? b.textContent?.trim()}`));
        for (const [i, name] of names.entries()) {
          if (done.has(name)) continue;
          done.add(name);
          // (Four busy cores take half a second for a click. What lies under something else is never clicked.)
          await buttons.nth(i).click({ timeout: 2000, noWaitAfter: true }).catch(() => {});
          await page.waitForTimeout(60);
          if (await opened(page)) { shown++; await look(page, `#/${hash}, “${name}”`, found); }
          for (let n = 0; n < 3 && await opened(page); n++) await page.keyboard.press('Escape');
          if (!page.url().endsWith(`#/${hash}`)) await open(page, hash);
        }
      }
      await page.unrouteAll({ behavior: 'ignoreErrors' }); // (A file still on its way isn't needed any more.)
      await context.close();
    }));
    assert.ok(shown > 100, `${shown} opened`);
    assert.deepEqual([...found.values()], []);
  });

  test('on a phone of 360 px no two tiles of Home read the same, and a curve’s source on Cooling keeps its first letters, in every language', async () => {
    /** What of each text reads as cut (its letters before the “…”). @param {import('playwright-core').Page} page @param {string} css */
    const reads = (page, css) => page.evaluate((sel) => [...document.querySelectorAll(sel)].filter((el) => el.getClientRects().length).map((el) => {
      const text = el.textContent?.trim() ?? '';
      if (el.scrollWidth <= el.clientWidth + 1) return text;
      const range = document.createRange(), node = [...el.childNodes].find((n) => n.nodeType === Node.TEXT_NODE && n.textContent?.trim()) ?? el.firstChild;
      if (!node) return '';
      const room = el.getBoundingClientRect().width;
      let n = 0;
      for (let k = 1; k <= (node.textContent?.length ?? 0); k++) {
        range.setStart(node, 0);
        range.setEnd(node, k);
        if (range.getBoundingClientRect().width > room) break;
        n = k;
      }
      return `${(node.textContent ?? '').slice(0, n).trim()}…`;
    }), css);
    for (const language of ['en-GB', 'de-DE', 'es-ES', 'fr-FR', 'pt-BR']) {
      const { page, context } = await h.page({ width: 360, height: 800, touch: true, language });
      await open(page, 'home');
      await page.waitForSelector('cd-home-page .home-sec[data-id="system"] .kit-tile-label');
      await page.waitForTimeout(500);
      const tiles = await reads(page, 'cd-home-page .home-sec[data-id="system"] .kit-tile-label');
      assert.equal(new Set(tiles).size, tiles.length, `${language}: ${tiles.join(' | ')}`);
      await open(page, 'cooling');
      await page.waitForSelector('.cool-src-name');
      const sources = await reads(page, '.cool-src-name');
      for (const x of sources) assert.ok(!/^.{0,2}…$/u.test(x), `${language}: a curve’s source reads “${x}”`);
      await context.close();
    }
  });

  test('on every page', async () => {
    // (The kit's page is the developers' own.)
    const pages = PAGES.filter((p) => p !== 'kit'), found = new Map();
    await Promise.all(Array.from({ length: AT_ONCE }, async () => {
      const { page, context } = await h.page({ language: 'de-DE' });
      await markTranslations(page, h.file);
      for (let hash; (hash = pages.shift()) !== undefined;) {
        await open(page, hash);
        await page.waitForTimeout(700);
        await look(page, `#/${hash}`, found);
      }
      await page.unrouteAll({ behavior: 'ignoreErrors' }); // (A file still on its way isn't needed any more.)
      await context.close();
    }));
    assert.deepEqual([...found.values()], []);
  });
});
