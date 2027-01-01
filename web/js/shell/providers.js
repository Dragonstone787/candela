// @ts-check
// The shell's search providers (shell/search.js): the pages and their tabs,
// Settings' categories and settings, the devices, the sensors and a few actions.
// Loaded with the command palette. Each is a fallback: a page that registers a
// provider with the same id is searched instead.

import { activateProfile } from '../shell.js';
import { apiMaybe, deviceHref, loadDevices, store } from '../core.js';
import { KIND_LABEL, lcdFor, loadLcds } from '../data.js';
import { brandList, brandsOf, OWN } from '../lib/brands.js';
import { modulesHref } from '../lib/hardware.js';
import { pageHref } from '../lib/route.js';
import { formatNumber } from '../lib/i18n.js';
import { sayModules } from '../lib/module-words.js';
import { partName, sensorNameOf } from '../lib/reading-names.js';
import { isObj } from '../lib/util.js';
import { loadArea } from '../language.js';
import { showsRate } from '../pages/devices/model.js';
import { status } from '../state.js';
import { NAV, navHref, navLabel, navShows } from './pages.js';
import { now, toggleLights } from './now-state.js';
import { registerSearchProvider } from './search.js';
import { navExtras } from './state.js';
import { t } from './words.js';

/** More words each page is found by. */
const PAGE_WORDS = /** @type {Record<string, string>} */ ({
  home: 'dashboard overview start',
  devices: 'hardware rgb controllers screens lcd displays dashboard windows',
  lighting: 'effects layout rgb leds scene',
  cooling: 'fans pumps fan control curves safety',
  performance: 'gpu graphics card tuning overclock clocks power limit',
  osd: 'osd overlay fps hud in-game',
  monitor: 'sensors readings temperatures alerts calculated',
  audio: 'sound speakers headphones microphones volume music levels',
  games: 'game lighting razer chroma corsair icue logitech lightsync steelseries gamesense asus aura alienware lightfx sdk data sources adapters library installed steam epic launcher',
  keyboard: 'keys keybinds hotkeys shortcuts layout layouts mouse button buttons side games',
  profiles: 'automatic rules switch',
  modules: 'drivers hardware brands custom types rules turn on supported devices found usb',
  settings: 'options preferences configuration',
  capture: 'tools usb wireshark pcap modules',
});

/** The tabs and parts of pages that exist today, under their page. */
function pageParts() {
  const under = (/** @type {string} */ page, /** @type {string} */ title, /** @type {string} */ href, /** @type {string} */ words = '') => ({
    title, sub: navLabel(page), href, icon: NAV.find((p) => p.name === page)?.icon, keywords: words.split(' ').filter(Boolean),
  });
  return [
    under('lighting', t('search.lighting.effects'), '#/lighting', 'layers'),
    under('lighting', t('search.lighting.layout'), '#/lighting/layout', 'layout placement canvas'),
    under('monitor', t('search.monitor.readings'), '#/monitor', 'sensors'),
    under('monitor', t('search.monitor.calculated'), '#/monitor/calculated', 'formula'),
    under('monitor', t('search.monitor.alerts'), '#/monitor/alerts', 'shutdown notify sounds'),
    under('monitor', t('search.monitor.games'), '#/monitor/games', 'played records benchmark lows'),
    under('audio', t('search.audio.programs'), '#/audio', 'mixer mixes stream channels faders programs chatmix'),
    under('audio', t('search.audio.devices'), '#/audio', 'speakers headphones playback microphone mic line-in levels effects'),
    under('audio', t('search.audio.profiles'), '#/audio/profiles', 'game profiles switch'),
    under('audio', t('search.audio.lighting'), '#/audio/lighting', 'sound reactions listen lights screens now playing'),
    under('keyboard', t('search.keyboard.hotkeys'), '#/keyboard', 'shortcuts keybinds global keys macro f13 push to talk mute microphone mouse button side buttons back forward middle wheel'),
    under('keyboard', t('search.keyboard.keys'), '#/keyboard/keys', 'keychron lemokey qmk via remap keymap layer fn knob macro key swap'),
    under('keyboard', t('search.keyboard.layouts'), '#/keyboard/layouts', 'qwertz qwerty azerty dvorak colemak umlauts dead keys language'),
    under('keyboard', t('search.keyboard.games'), '#/keyboard/games', 'game keybinds bindings controls free keys war thunder elite dangerous star citizen'),
    under('osd', t('search.osd.settings'), '#/osd/settings', 'overlay options'),
    under('osd', t('search.osd.textStyle'), '#/osd/settings/text-style', 'overlay font colours colors size bold'),
    under('osd', t('search.osd.when'), '#/osd/settings/when', 'overlay hotkey key fullscreen windows programs always never updates'),
    under('osd', t('search.osd.fps'), '#/osd/settings/frame-rate', 'rtss rivatuner etw overlay lighting signals'),
    under('profiles', t('search.profiles.automatic'), '#/profiles/automatic', 'rules process game times switch'),
  ];
}

registerSearchProvider({
  id: 'pages',
  group: 'pages',
  items: () => [
    ...NAV.filter((p) => navShows(p, navExtras.value)).map((p) => ({
      title: navLabel(p.name), href: navHref(p.name), icon: p.icon, shortcut: p.key ? `G ${p.key.toUpperCase()}` : undefined,
      keywords: (PAGE_WORDS[p.name] ?? '').split(' '),
    })),
    ...pageParts(),
  ],
}, { fallback: true });

/**
 * Settings' categories and every one of their settings, from the Settings page's
 * index (pages/settings/search-index.js: plain data that imports nothing, asked
 * for as the palette loads, so the start loads no page). A setting's link opens
 * its category, and the page scrolls to its row, marks it and puts the focus on it.
 */
const settingsIndex = import('../pages/settings/search-index.js');
registerSearchProvider({
  id: 'settings',
  group: 'settings',
  items: async () => {
    const { CATEGORIES, PLACES, SETTINGS, settingOn } = await settingsIndex;
    const platform = status.value?.platform;
    const page = navLabel('settings');
    const cats = new Map(CATEGORIES.map((c) => [c.id, c]));
    // Settings on a page of their own (the Audio page's) are under that page. Two
    // of them may lead to one address (a tab, and the effects on it), so their
    // ids for the recent picks are their own.
    const places = new Map(PLACES.map((p) => [p.id, p]));
    // A part of a page is there already, under Pages.
    const parts = new Set(pageParts().map((p) => `${p.href} ${p.title}`));
    return [
      ...CATEGORIES.map((c) => ({ title: c.title, sub: page, href: c.link, icon: c.icon, keywords: [...c.keywords] })),
      ...SETTINGS.filter((e) => settingOn(e, platform) && !parts.has(`${e.link} ${e.title}`)).map((e) => {
        const place = places.get(e.category);
        return {
          ...(place ? { id: `settings:${e.category}/${e.id}` } : {}),
          title: e.title, sub: place ? place.title : `${page} › ${cats.get(e.category)?.title ?? ''}`, href: e.link,
          icon: (place ?? cats.get(e.category))?.icon, keywords: [...e.keywords],
        };
      }),
    ];
  },
}, { fallback: true });

registerSearchProvider({
  id: 'devices',
  group: 'devices',
  items: async () => {
    await Promise.all([loadDevices().catch(() => {}), loadLcds().catch(() => {})]);
    const devs = (Array.isArray(store.devices) ? store.devices : []).filter((d) => isObj(d) && d.id);
    const off = (/** @type {any} */ x) => (x.enabled === false ? t('search.device.off') : '');
    return [
      ...devs.map((d) => ({
        title: String(d.name || d.id),
        sub: [KIND_LABEL[/** @type {keyof typeof KIND_LABEL} */ (d.kind)] ?? '', off(d)].filter(Boolean).join(' · '),
        href: deviceHref(d.id),
        icon: 'devices',
        keywords: [String(d.kind ?? ''), String(d.source ?? '')],
      })),
      // Screens are in Devices too: one built into a device is that device's
      // Screen tab, one of its own (a dashboard window) an entry.
      ...(Array.isArray(store.lcds) ? store.lcds : []).filter((l) => isObj(l) && l.id).map((l) => {
        const owner = devs.find((d) => lcdFor(d) === l);
        return {
          id: `devices:screen:${l.id}`,
          title: owner ? t('search.device.screen') : String(l.name || l.id),
          sub: [owner ? String(owner.name || owner.id) : t('search.device.screen'), off(l)].filter(Boolean).join(' · '),
          href: deviceHref(owner ? owner.id : l.id, 'screen'),
          icon: 'lcd',
          keywords: ['screen', 'lcd', 'display', String(l.name ?? '')],
        };
      }),
    ];
  },
}, { fallback: true });

// The modules by name, and the brands with several of them, each opening its
// side sheet on the Modules page.
registerSearchProvider({
  id: 'modules',
  group: 'modules',
  label: navLabel('modules'),
  items: async () => {
    // An older service has none; no answer: none either.
    const [r] = await Promise.all([apiMaybe('/api/modules').catch(() => null), loadArea('catalogue')]);
    const mods = (Array.isArray(r?.modules) ? sayModules(r).modules : []).filter((/** @type {any} */ m) => isObj(m) && m.id && m.name && Array.isArray(m.connected));
    const state = (/** @type {any} */ m) => (m.kind === 'external' ? '' : t(m.installed ? 'search.modules.on' : 'search.modules.off'));
    return [
      ...mods.map((/** @type {any} */ m) => ({
        title: String(m.name), sub: state(m), href: modulesHref({ module: String(m.id), more: [] }), icon: 'modules',
        keywords: [...brandsOf(m), String(m.english ?? ''), String(m.category ?? ''), 'module', 'driver'],
      })),
      ...brandList(mods).filter((b) => b.modules.length > 1 && !(b.name === OWN)).map((b) => ({
        title: b.slug === 'any-brand' ? t('search.modules.anyBrand') : b.name, sub: t('search.modules.brand'), href: modulesHref({ brand: b.slug }), icon: 'modules', keywords: ['brand', 'modules'],
      })),
    ];
  },
}, { fallback: true });

registerSearchProvider({
  id: 'sensors',
  group: 'sensors',
  items: async () => {
    // An older service has none; no answer: none either.
    const [d] = await Promise.all([apiMaybe('/api/sensors').catch(() => null), loadArea('readings')]);
    const readings = Array.isArray(d?.readings) ? d.readings : [];
    // A device's update rate ("Update rate" of each device Candela drives) only
    // while Settings › Expert shows it.
    const rates = showsRate();
    return readings.filter((r) => isObj(r) && r.id && r.label && (rates || !/^candela\/.+\/update_rate$/.test(String(r.id)))).map((r) => {
      const value = typeof r.value === 'number' ? `${formatNumber(r.value, { maximumFractionDigits: 1 })}${r.unit ? ` ${r.unit}` : ''}` : '';
      return {
        id: `sensors:${r.id}`,
        title: sensorNameOf(String(r.id), String(r.label)),
        sub: [partName(String(r.hardware ?? '')), value].filter(Boolean).join(' · '),
        // Monitor opens the reading's card and marks its row.
        href: pageHref('monitor', 'reading', String(r.id)),
        icon: 'sensors',
        keywords: [String(r.label), String(r.kind ?? ''), String(r.hardware ?? '')],
        copy: value || undefined,
      };
    });
  },
}, { fallback: true });

registerSearchProvider({
  id: 'actions',
  group: 'actions',
  items: async () => {
    const { profiles, active, brightness, here } = now.value;
    // The Now popover has the monitors' sliders (a phone has the block in its More sheet).
    const block = /** @type {HTMLElement | null} */ (document.getElementById('shell-now'));
    const monitors = here && block ? (await apiMaybe('/api/displays/brightness?fresh=false').catch(() => null))?.monitors : null;
    return [
      ...(here ? [{ id: 'actions:lights', title: brightness > 0.001 ? t('search.lightsOff') : t('search.lightsOn'), icon: brightness > 0.001 ? 'lighting-off' : 'lighting', keywords: ['lights', 'brightness', 'off', 'on'], run: toggleLights }] : []),
      ...(monitors?.length ? [{ id: 'actions:monitors', title: t('search.monitors'), icon: 'sun', keywords: ['screen', 'display', 'ddc', 'dim', 'brighter', 'darker'], run: () => { if (!block?.matches(':popover-open')) block?.showPopover(); } }] : []),
      ...profiles.filter((p) => p !== active).map((p) => ({ id: `actions:profile:${p}`, title: t('search.switchTo', { profile: p }), icon: 'profiles', keywords: ['profile'], run: () => activateProfile(p) })),
    ];
  },
}, { fallback: true });
