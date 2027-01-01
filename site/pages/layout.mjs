import { DISCORD, GITHUB, ORIGIN, either, esc, pages } from '../lib.mjs';
import { LANGUAGES, dirOf, language, t } from '../i18n.mjs';

export const icon = {
  search: '<path d="M7 12.5a5.5 5.5 0 1 0 0-11 5.5 5.5 0 0 0 0 11Zm4-1.5 3.5 3.5"/>', menu: '<path d="M2 4h12M2 8h12M2 12h12"/>', theme: '<path d="M8 2a6 6 0 1 0 0 12Z" fill="currentColor"/><circle cx="8" cy="8" r="6"/>',
  github: '<path fill="currentColor" stroke="none" d="M8 0C3.580 0 0 3.580 0 8c0 3.540 2.290 6.530 5.470 7.590.4.070.550-.170.550-.380 0-.190-.010-.820-.010-1.490-2.010.370-2.530-.490-2.690-.940-.090-.230-.480-.940-.820-1.130-.280-.150-.680-.520-.010-.530.630-.010 1.080.580 1.230.820.720 1.210 1.870.870 2.330.660.070-.520.280-.870.510-1.070-1.780-.2-3.640-.890-3.640-3.950 0-.870.310-1.590.820-2.150-.080-.2-.360-1.020.080-2.120 0 0 .670-.210 2.2.820.640-.180 1.320-.270 2-.270s1.360.090 2 .270c1.530-1.040 2.2-.820 2.2-.820.440 1.1.160 1.920.080 2.120.510.560.820 1.270.820 2.150 0 3.070-1.870 3.750-3.650 3.950.290.250.540.730.540 1.480 0 1.070-.010 1.930-.010 2.2 0 .210.150.460.550.380A8 8 0 0 0 16 8c0-4.420-3.580-8-8-8Z"/>',
  discord: '<path fill="currentColor" stroke="none" transform="scale(.6667)" d="M20.317 4.3698a19.7913 19.7913 0 00-4.8851-1.5152.0741.0741 0 00-.0785.0371c-.211.3753-.4447.8648-.6083 1.2495-1.8447-.2762-3.68-.2762-5.4868 0-.1636-.3933-.4058-.8742-.6177-1.2495a.077.077 0 00-.0785-.037 19.7363 19.7363 0 00-4.8852 1.515.0699.0699 0 00-.0321.0277C.5334 9.0458-.319 13.5799.0992 18.0578a.0824.0824 0 00.0312.0561c2.0528 1.5076 4.0413 2.4228 5.9929 3.0294a.0777.0777 0 00.0842-.0276c.4616-.6304.8731-1.2952 1.226-1.9942a.076.076 0 00-.0416-.1057c-.6528-.2476-1.2743-.5495-1.8722-.8923a.077.077 0 01-.0076-.1277c.1258-.0943.2517-.1923.3718-.2914a.0743.0743 0 01.0776-.0105c3.9278 1.7933 8.18 1.7933 12.0614 0a.0739.0739 0 01.0785.0095c.1202.099.246.1981.3728.2924a.077.077 0 01-.0066.1276 12.2986 12.2986 0 01-1.873.8914.0766.0766 0 00-.0407.1067c.3604.698.7719 1.3628 1.225 1.9932a.076.076 0 00.0842.0286c1.961-.6067 3.9495-1.5219 6.0023-3.0294a.077.077 0 00.0313-.0552c.5004-5.177-.8382-9.6739-3.5485-13.6604a.061.061 0 00-.0312-.0286zM8.02 15.3312c-1.1825 0-2.1569-1.0857-2.1569-2.419 0-1.3332.9555-2.4189 2.157-2.4189 1.2108 0 2.1757 1.0952 2.1568 2.419 0 1.3332-.9555 2.4189-2.1569 2.4189zm7.9748 0c-1.1825 0-2.1569-1.0857-2.1569-2.419 0-1.3332.9554-2.4189 2.1569-2.4189 1.2108 0 2.1757 1.0952 2.1568 2.419 0 1.3332-.946 2.4189-2.1568 2.4189Z"/>',
  globe: '<circle cx="8" cy="8" r="6.300"/><path d="M1.700 8h12.600M8 1.700c-4.500 4.200-4.500 8.400 0 12.600M8 1.700c4.500 4.200 4.500 8.400 0 12.600"/>',
  pause: '<path d="M5.5 3v10M10.5 3v10"/>', play: '<path d="M5 3l8 5-8 5Z"/>', file: '<path d="M3.5 1.5h6l3 3v10h-9ZM9.5 1.5v3h3"/>', folder: '<path d="M1.5 3.5h5l1.5 2h6.5v8h-13Z"/>', left: '<path d="M10 3 5 8l5 5"/>', right: '<path d="m6 3 5 5-5 5"/>', copy: '<path d="M5.5 5.5h8v8h-8ZM10.500 5.500v-3h-8v8h3"/>', check: '<path d="m3 8.500 3.500 3.500L13 4.500"/>',
};
export const svg = (n) => `<svg class="i" viewBox="0 0 16 16" aria-hidden="true">${icon[n]}</svg>`;
const all = pages();
/** A page's title: the guide's in the language on show, the dev docs' in English. */
export const titleOf = (p) => (p.dev ? p.title : t(p.title));

/** The words of a page's first paragraph (HTML), cut at 155 characters on a word; '' without one. @param {string} body */
export function firstWords(body) {
  const p = /<p\b[^>]*>([\s\S]*?)<\/p>/.exec(body)?.[1] ?? '';
  const text = p.replace(/<[^>]*>/g, '').replace(/&(amp|lt|gt|quot|#39|nbsp);/g, (_, e) => ({ amp: '&', lt: '<', gt: '>', quot: '"', '#39': "'", nbsp: ' ' })[e]).replace(/\s+/g, ' ').trim();
  if (text.length <= 155) return text;
  const cut = text.slice(0, 154), at = cut.lastIndexOf(' ');
  return (at > 80 ? cut.slice(0, at) : cut).replace(/[\s,;:.]+$/, '') + '…';
}

/** What search engines and link previews read: `about`, the page's own description. A page with only English text names the English one as the real one. */
const known = (url, title, lang, english, about) => { const real = (id) => `${ORIGIN}/${dirOf(id)}${url}`; return `<link rel="canonical" href="${real(english ? 'en' : lang)}">
${english ? '' : [...LANGUAGES.map((l) => `<link rel="alternate" hreflang="${l.id}" href="${real(l.id)}">`), `<link rel="alternate" hreflang="x-default" href="${real('en')}">`].join('\n') + '\n'}<meta name="description" content="${esc(about)}">
<meta property="og:title" content="${esc(title || 'Candela')}"><meta property="og:description" content="${esc(about)}"><meta property="og:type" content="website"><meta property="og:url" content="${real(lang)}">
<meta property="og:image" content="${ORIGIN}/preview.png"><meta property="og:image:width" content="1200"><meta property="og:image:height" content="630"><meta name="twitter:card" content="summary_large_image">`; };

/** Everything around a page. `url` ends in a slash and is without the language's folder; '' is the front page. `english`: its text is in English in every language. `lost`: the page for an address that isn't there, at any depth. */
export function layout({ url, title, section, body, side = '', toc = [], scripts = [], cls = '', english = false, lost = false, description = '', whole = '', head = '' }) {
  // Its own description: as given, else its first paragraph, else what Candela is.
  const about = description || firstWords(body) || t('Candela controls the lights, fans and screens in your PC, whichever brands they come from.');
  const lang = language(), base = '../'.repeat(url.split('/').length - 1), root = (lang === 'en' ? '' : '../') + base; // the language's folder, and the site's
  const to = (from, u) => { const [p, h] = u.split('#'); return (from + p || './') + (h ? '#' + h : ''); };
  const at = (u) => (/\.[a-z0-9]+$/.test(u) ? root + u : u.startsWith('demo/') ? to(root, u.replace('demo/', `demo/?lang=${lang}`)) : to(base, u));
  const fix = (h) => h.replace(/(href|src|srcset|data-src)="~\/([^"]*)"/g, (_, a, u) => `${a}="${at(u)}"`);
  const tab = (u, n, s) => `<a class="to-${s}" href="~/${u}"${section === s ? ' aria-current="true"' : ''}>${n}</a>`, name = LANGUAGES.find((l) => l.id === lang).name;
  return fix(`<!doctype html>
<html lang="${lang}"${url === '' && lang === 'en' && !lost ? ' data-start' : ''}>
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light dark">
<title>${esc(whole || (title ? title + ' | Candela' : 'Candela'))}</title>
${lost ? `<base href="/${dirOf(lang)}">\n<meta name="robots" content="noindex">` : known(url, whole || title, lang, english, about)}${head ? '\n' + head : ''}
<link rel="icon" href="~/icon.svg" type="image/svg+xml">
${['barlow-latin-400', 'barlow-latin-500', 'barlow-latin-600', 'barlow-semi-condensed-latin-600'].map((f) => `<link rel="preload" href="~/fonts/${f}-normal.woff2" as="font" type="font/woff2" crossorigin>`).join('\n')}
<link rel="stylesheet" href="~/site.css">
<script src="~/theme.js"></script>
</head>
<body class="at-${section} ${cls}" data-root="${root}" data-base="${base || './'}">
<a class="skip" href="#main">${t('Skip to the text')}</a>
<header class="top">
  ${side ? `<button class="tool menu" type="button" aria-label="${t('Contents')}" aria-expanded="false" aria-controls="side">${svg('menu')}</button>` : ''}
  <a class="brand" href="~/"><img src="~/icon.svg" width="28" height="28" alt="">Candela</a>
  <nav aria-label="${t('Site')}"><a class="wide" href="~/#features"${section === 'features' ? ' aria-current="true"' : ''}>${t('Features')}</a>${tab('docs/', t('Documentation'), 'docs')}${tab('dev/', t('For developers'), 'dev')}<a class="wide" href="~/#devices">${t('Devices')}</a></nav>
  <button class="find" type="button" data-search>${svg('search')}<span>${t('Search')}</span><kbd>/</kbd></button>
  <details class="langs"><summary class="tool" aria-label="${t('Language')}: ${name}">${svg('globe')}<span aria-hidden="true">${lang.slice(0, 2).toUpperCase()}</span></summary><div><ul>${LANGUAGES.map((l) => `<li><a href="${to(root, dirOf(l.id) + url)}" lang="${l.id}" hreflang="${l.id}"${l.id === lang ? ' aria-current="true"' : ''}>${l.name}${l.id === lang ? svg('check') : ''}</a></li>`).join('')}</ul><p>${t('All but English are translated with AI.')}</p></div></details>
  ${either(`<a class="tool wide" href="${GITHUB}" aria-label="${t('Candela on GitHub')}">${svg('github')}</a>`, '')}
  <a class="tool wide discord" href="${DISCORD}" aria-label="${t('Candela on Discord')}">${svg('discord')}</a>
  <button class="tool" type="button" data-theme-switch aria-label="${t('Light or dark')}">${svg('theme')}</button>
  ${either(`<a class="btn small wide" href="~/#download">${t('Download')}</a>`, `<a class="btn small wide" href="~/#program">${t('Try it here')}</a>`)}
</header>
${side ? `<div class="frame${toc.length ? ' has-toc' : ''}">
<aside class="side" id="side"><nav aria-label="${t(section === 'dev' ? 'For developers' : 'Documentation')}"><p class="other">${section === 'dev' ? `<a href="~/docs/">${t('Documentation')}</a>` : `<a href="~/dev/">${t('For developers')}</a>`}</p>${side}</nav><script>showSide()</script></aside>
<main id="main"${english && lang !== 'en' ? ' lang="en"' : ''}>${body}</main>
${toc.length ? `<aside class="toc"><nav aria-label="${t('On this page')}"><p>${t('On this page')}</p><ul>${toc.map(([id, t]) => `<li><a href="#${id}">${esc(t)}</a></li>`).join('')}</ul></nav></aside>` : ''}
</div>` : `<main id="main">${body}</main>`}
<footer class="foot">
  <p>${t('An independent project, without a warranty. Product names and trademarks belong to their owners.')}</p>
  <ul><li><a href="~/#features">${t('Features')}</a></li><li><a href="~/docs/">${t('Documentation')}</a></li><li><a href="~/dev/">${t('For developers')}</a></li>${either(`<li><a href="${GITHUB}">GitHub</a></li>`, '')}<li><a href="${DISCORD}">Discord</a></li><li><a href="~/docs/disclaimer/">${t('Disclaimer')}</a></li><li><a href="~/docs/website-privacy/">${t('Privacy')}</a></li><li><a href="~/LICENSE.txt">${t('Licence')}</a></li><li><a href="~/THIRD-PARTY-NOTICES.txt">${t('Third-party licences')}</a></li>${either(`<li><a href="${GITHUB}/blob/main/SECURITY.md">${t('Security')}</a></li>`, '')}</ul>
</footer>
<dialog class="search" aria-label="${t('Search the documentation')}"><form method="dialog"><label>${svg('search')}<input type="search" placeholder="${t('Search the documentation')}" autocomplete="off" spellcheck="false"></label><button type="button" class="tool" data-close aria-label="${t('Close')}">Esc</button></form><ul></ul></dialog>
${lang === 'en' ? '' : `<script src="${base}words.js" defer></script>\n`}<script src="~/site.js" defer></script>
${scripts.map((s) => `<script src="~/${s}" ${/^(lights|live)\.js$/.test(s) ? 'type="module"' : 'defer'}></script>`).join('\n')}
</body>
</html>
`);
}

/** The list of pages at the left. Long groups open when one of their pages is shown. */
export function sidebar(dev, current) {
  const named = (g) => (dev ? g : t(g));
  const groups = new Map(); for (const p of all.filter((p) => p.dev === dev)) groups.set(p.group, [...(groups.get(p.group) || []), p]);
  const li = (p) => `<li${p.depth ? ' class="sub"' : ''}><a href="~/${p.url}"${p.url === current ? ' aria-current="page"' : ''}>${esc(titleOf(p))}</a></li>`;
  return [...groups].map(([g, ps]) => (ps.length > 15 ? `<details${ps.some((p) => p.url === current) ? ' open' : ''}><summary>${esc(named(g))}</summary><ul>${ps.map(li).join('')}</ul></details>` : `<h2>${esc(named(g))}</h2><ul>${ps.map(li).join('')}</ul>`)).join('');
}
