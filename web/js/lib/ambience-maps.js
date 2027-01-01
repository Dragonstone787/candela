// @ts-check
// "Use for screen ambience" of a monitor backlight (editors/monitor-setup.js): the
// edge map of each monitor goes into the screen-ambience layer that follows that
// monitor, and only there (no DOM).

import { isObj, num } from './util.js';

/**
 * One monitor of `GET /api/devices/{id}/edge_map`.
 * @typedef {{ name?: string, map: any[] }} MonitorMap
 */

/**
 * The screen a screen-ambience effect follows, by its index in `screens` (the
 * stable id first, as the layer editor pins it), else its own index.
 * @param {any} effect @param {{ index: number, id?: string }[]} screens
 */
export function screenOf(effect, screens) {
  const id = typeof effect?.screen_id === 'string' ? effect.screen_id : '';
  const sc = id ? screens.find((s) => s?.id === id) : null;
  return sc ? num(sc.index) : num(effect?.screen, 0);
}

/**
 * Puts the edge maps of device `id` into every screen-ambience layer of `scene`:
 * the shared layers and those below them, and the device's own layers and those
 * below. With several monitors each layer gets the map of the monitor whose
 * screen it follows (monitor `i` is screen `i`, as the layers made for them are),
 * and a layer that follows none of them keeps what it has. Other devices' entries
 * stay. Returns how many layers were given a map.
 * @param {any} scene @param {string} id @param {MonitorMap[]} monitors
 * @param {{ index: number, id?: string }[]} [screens]
 */
export function fitAmbience(scene, id, monitors, screens = []) {
  let n = 0;
  const own = isObj(scene?.devices) ? scene.devices[id] : null;
  for (const list of [scene?.layers, scene?.below, own?.layers, own?.below]) {
    for (const l of Array.isArray(list) ? list : []) {
      if (l?.effect?.type !== 'screen_ambience') continue;
      const m = monitors.length > 1 ? monitors[screenOf(l.effect, screens)] : monitors[0];
      if (!m) continue;
      const others = Array.isArray(l.effect.map) ? l.effect.map.filter((/** @type {any} */ x) => x?.device !== id) : [];
      l.effect.map = [...others, ...m.map];
      n++;
    }
  }
  return n;
}

/**
 * The screen-ambience layers for the monitors of a backlight that has none yet:
 * one for each, following its screen (with the screen's stable id, so another
 * monitor plugged in later doesn't switch it).
 * @param {MonitorMap[]} monitors @param {{ example?: any, en?: string, name?: string }} amb
 * @param {string} unmapped @param {{ index: number, id?: string }[]} [screens]
 */
export function ambienceLayers(monitors, amb, unmapped, screens = []) {
  const many = monitors.length > 1;
  const title = amb.en || amb.name || '';
  return monitors.map((m, i) => {
    const id = screens.find((s) => num(s?.index) === i)?.id;
    const screen = many ? { screen: i, ...(typeof id === 'string' && id ? { screen_id: id } : {}) } : {};
    return {
      name: many ? m.name || `${title} ${i + 1}` : title, enabled: true,
      effect: { ...structuredClone(amb.example ?? {}), map: m.map, unmapped, ...screen }, blend: 'normal', opacity: 1, zones: null,
    };
  });
}
