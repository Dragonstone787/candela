// @ts-check
// The modules as they are said in the language on show: their names, what they do,
// and how their devices are connected and what Candela can do with them
// (GET /api/modules, in English). The words are in the area `catalogue`: names,
// connections and features under the English texts, the long descriptions under the
// module's id. The names of brands and devices stay as they are.

import { served } from './i18n.js';

/** A module's name, whole or without its brand (lib/brands.js, shortName). @param {string} name */
export const moduleName = (name) => served('catalogue.names', name);

/** What a module does. @param {{ id: string, about?: string }} m */
export function moduleAbout(m) {
  const said = served('catalogue.about', m.id);
  return said === m.id ? m.about || '' : said;
}

/** How a device is connected. @param {string} text */
export const connectionName = (text) => served('catalogue.links', text);

/** What Candela can do with a device ("Fan speed"). @param {string} text */
export const featureName = (text) => served('catalogue.features', text);

/**
 * The answer of GET /api/modules in the language on show. Each module keeps the
 * service's name as `english`: a search finds it by both, and its short name is
 * made from it.
 * @template {{ modules?: any[], found?: any[] }} T
 * @param {T} data @returns {T}
 */
export function sayModules(data) {
  if (!Array.isArray(data?.modules)) return data;
  return {
    ...data,
    modules: data.modules.map((m) => ({
      ...m,
      english: m.name,
      name: moduleName(String(m.name || m.id)),
      about: moduleAbout(m),
      devices: (Array.isArray(m.devices) ? m.devices : []).map((/** @type {any} */ d) => ({
        ...d,
        ...(d.connection ? { connection: connectionName(d.connection) } : null),
        ...(d.features ? { features: d.features.map(featureName) } : null),
      })),
    })),
  };
}
