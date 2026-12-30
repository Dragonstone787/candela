import { esc, pages } from '../lib.mjs';
import { svg, titleOf } from './layout.mjs';
import { t } from '../i18n.mjs';

// What each page is about, in a few words. A page without a line stops the build.
const ABOUT = {
  lighting: 'Choose effects, place your devices', 'effects-and-reactions': 'React to music, games, temperatures', 'network-lights': 'Hue, WLED, Govee, Nanoleaf and more', 'game-lighting': 'For games that only light one brand',
  cooling: 'Fan curves, pumps, emergencies', 'graphics-card': 'Less heat at the same speed', 'stability-test': 'Check whether your tuning holds', benchmark: 'Compare before and after', monitor: 'Every reading, now and over time', alerts: 'A message, a sound or a shutdown',
  screens: 'Temperatures and pictures', 'on-screen-display': 'Frame rate and temperatures over your game', audio: 'Microphone and volume',
  games: 'Which games work, and how', profiles: 'Another look when a game starts', hotkeys: 'Keys, mouse buttons, the taskbar icon', 'home-assistant': 'Your PC as one of the lamps', 'other-computers': 'At home, or anywhere with Tailscale',
  modules: 'Turn hardware and extras on or off', appearance: 'Themes, colours and language', 'settings-and-backup': 'Save your setup, move to a new PC', updates: 'New versions, and back to an old one', troubleshooting: "When something doesn't work", 'privacy-and-safety': 'What goes online, and anti-cheat', faq: 'Short answers', disclaimer: 'No warranty, and what that means', 'website-privacy': 'What happens when you open a page here',
  'fan-curves': 'Shared curves, two sensors, rpm', 'graphics-card-by-hand': 'Clocks, voltage, values for one game', 'design-a-screen': 'Build a layout and share it', 'stream-sound': 'Viewers hear something else than you', 'change-keys': 'Swap keys, add a layout to Windows', 'game-keys': 'Which keys are taken, which are free',
  'coding-agents': 'See when Claude Code or Codex needs you', server: 'A Linux machine without a screen', 'command-line': 'For scripts, servers and Linux', winusb: "When a fan or screen won't open", 'linux-permissions': 'Let your account open the devices',
};
const about = (p) => { const a = ABOUT[p.url.slice(5, -1)]; if (!a) throw new Error(`site/pages/docs.mjs: ${p.url} has no line`); return t(a); };

export function docsHome() {
  const by = new Map(); for (const p of pages().filter((p) => !p.dev && p.group !== 'Start')) by.set(p.group, [...(by.get(p.group) || []), p]);
  return `<div class="intro"><h1>${t('Documentation')}</h1><p>${t("How to set things up, and what to do when something doesn't work.")}</p>
<button class="find big" type="button" data-search>${svg('search')}<span>${t('What do you want to do?')}</span><kbd>/</kbd></button></div>
<h2 id="new">${t('New here')}</h2>
<ol class="path">
  <li><h3>${t('Install it')}</h3><p>${t('{w}Windows{/w}, {l}Linux{/l} or {m}Mac{/m}', { w: '<a href="~/docs/install-windows/">', '/w': '</a>', l: '<a href="~/docs/install-linux/">', '/l': '</a>', m: '<a href="~/docs/install-macos/">', '/m': '</a>' })}</p></li>
  <li><h3><a href="~/docs/first-steps/">${t('First steps')}</a></h3><p>${t('Turn on your hardware and see it light up')}</p></li>
  <li><h3><a href="~/docs/lighting/">${t('Light your devices')}</a></h3><p>${t('Choose an effect and make it yours')}</p></li>
</ol>
<div class="index">${[...by].map(([g, ps]) => `<section><h2>${esc(t(g))}</h2><ul>${ps.filter((p) => !p.depth).map((p) => `<li><a href="~/${p.url}">${esc(titleOf(p))}</a><span>${about(p)}</span></li>`).join('')}</ul></section>`).join('')}</div>`;
}
