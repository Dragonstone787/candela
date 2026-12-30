import { DISCORD, GITHUB, drawing, either, read } from '../lib.mjs';
import { svg } from './layout.mjs';
import { program } from './feature.mjs';
import { FEATURES } from '../features.mjs';
import { t } from '../i18n.mjs';

// The desk, in millimetres: where each drawing stands, left and top, on a sheet of 1510 by 567, with a margin of 30 at both sides.
const at = (x, y, w) => `left:calc(50% + ${x - 755} * var(--mm));top:calc(${y} * var(--mm));width:calc(${w} * var(--mm))`;

// What Candela takes, as the maker read it on their own PC with real devices (2026-12-28). Pretend devices cost far less, so
// numbers from the demo or a test PC don't belong here.
const COST = [['Service', 'Runs in the background and does all the work', '~68 MB', '~0.8 to 1.5 %', '~0.3 %'], ['Window', 'Only while you have it open', '~120 to 240 MB', '~0.1 to 1 %', '~0.1 to 0.3 %']];

const VERSION = read('Cargo.toml').match(/^version = "(.+)"/m)[1];

const WHAT = ['Memory', 'Processor', 'Graphics card'];

/** A game nobody made: hills at dusk, which drift by. Each ridge repeats after 1280. */
function scene() {
  const ridge = (y, waves) => { let d = ''; for (let x = 0; x <= 2560; x += 20) d += `${x ? 'L' : 'M'}${x} ${Math.round(y + waves.reduce((s, [n, a, p]) => s + a * Math.sin((x / 1280) * 2 * Math.PI * n + p), 0))}`; return d + 'V720H0Z'; };
  const stars = Array.from({ length: 46 }, (_, i) => `<circle cx="${(i * 397) % 1280}" cy="${(i * 211) % 330}" r="${i % 5 ? 1.1 : 1.8}"/>`).join('');
  return `<svg viewBox="0 0 1280 720" preserveAspectRatio="xMidYMax slice"><rect class="sky" width="1280" height="720"/><g class="stars">${stars}</g><path class="r1" d="${ridge(430, [[2, 34, 0], [5, 17, 1], [11, 6, 2]])}"/><path class="r2" d="${ridge(520, [[3, 30, 2], [7, 13, 0], [17, 4, 1]])}"/><path class="r3" d="${ridge(622, [[2, 26, 4], [5, 16, 3], [13, 5, 0]])}"/><path class="plane" d="M0 0 58-7 74-32 84-32 81-7 126-9 150-22 158-22 152 0 122 7 58 9 40 24 28 24 38 7 8 6Z" transform="translate(560 330) rotate(-7)"/></svg>`;
}

export function home({ effects }) {
  const part = (cls, art, title, url, text) => `<article class="${cls}"><div class="art">${art}</div><h3><a href="~/${url}">${title}</a></h3><p>${text}</p></article>`;
  const camel = (k) => k.replace(/_(\w)/g, (_, c) => c.toUpperCase());
  const go = [['lighting', 'Lighting'], ['effects', 'All effects'], ['cooling', 'Cooling'], ['performance', 'Graphics card'], ['monitor', 'Monitor'], ['osd', 'On-screen display'], ['keyboard', 'Keybinds'], ['games', 'Games'], ['modules/extensions/capture', 'Add a device']];
  const picture = `<picture><source srcset="~/shots/lighting-dark.webp" data-dark><img src="~/shots/lighting-light.webp" alt="${t('The Lighting page of the program')}" width="2250" height="1290" loading="lazy"></picture>`;
  const more = (id, name) => `<p class="on"><a href="~/${id}/">${t(name)}</a></p>`, tick = (n, name, on) => `<label><input type="checkbox" value="${n}"${on ? ' checked' : ''}>${t(name)}</label>`;
  return `
<section class="desk" aria-label="Candela">
  <div class="stage">
    ${drawing('fans', { style: at(0, 14, 366.3) })}
    ${drawing('gpu', { style: at(4, 470, 357.6) })}
    ${drawing('strip', { cls: 'monitor', style: at(435.6, 0, 638.7) })}
    ${drawing('keyboard', { style: at(470, 420, 446) })}
    ${drawing('mouse', { style: at(968, 424, 63.9) })}
    ${drawing('cooler', { style: at(1146, 0, 360) })}
    ${drawing('board', { style: at(1187, 250, 277) })}
    ${drawing('memory', { style: at(1378, 262, 36.2) })}
    <div class="screen">
      <h1>${t('One program for your lights and fans')}</h1>
      <div class="lead"><p>${t("Devices from different makers, all in one place. It's free, and there's no account.")}</p><p class="go">${either(`<a class="btn" href="#download">${t('Download')}</a><a class="btn plain" href="#program">${t('Try it here')}</a>`, `<a class="btn" href="#program">${t('Try it here')}</a><a class="btn plain" href="${DISCORD}">${t('Candela on Discord')}</a>`)}</p></div>
    </div>
  </div>
  <div class="lab">
    <div class="effects" role="group" aria-label="${t('Effect')}">${effects.map((e, i) => `<button type="button" data-effect="${e.kind}" aria-pressed="${!i}"><canvas width="110" height="8" aria-hidden="true"></canvas>${t(e.name, null, camel(e.kind))}</button>`).join('')}</div>
    <div class="acts"><button type="button" class="btn plain small" data-hit>${t('Take a hit')}</button><button type="button" class="tool" data-pause aria-label="${t('Pause the lights')}">${svg('pause')}</button></div>
  </div>
</section>

<section class="parts wrap" id="features">
  <header><h2>${t('What it controls')}</h2><p>${t('All your devices show one picture together, so a wave starts at the fans and ends at the mouse. You can also give each one its own light.')}</p></header>
  ${part('a', drawing('fans', { zones: [0, 1, 2], view: [-1, -1, 368.300, 122] }), t('Fans and pumps'), 'cooling/', t('Curves follow any temperature, or two at once. If a curve has no sensor left or something gets too hot, the fans go to full speed.'))}
  ${part('b', drawing('board', {}) + drawing('memory', {}), t('Screens and memory'), 'screens/', t("Temperatures, the song that's playing or your own picture on the cooler's screen. On AMD boards, memory sticks light up with the rest."))}
  ${part('c', drawing('gpu', {}), t('Graphics card'), 'graphics-card/', t('It can look for an undervolt and test it for you, or you set clocks and fans by hand. Nothing changes until you click Apply.'))}
  ${part('d', drawing('keyboard', {}) + drawing('mouse', {}), t('Keyboards and mice'), 'keys/', t('Light up every key on its own, set hotkeys, and on some keyboards change what a key does. For now, DPI and polling rate only work on one ASUS mouse.'))}
  ${part('e', drawing('strip', { cls: 'monitor' }), t('Strips and lamps'), 'lighting/', t('LED strips on a controller, and lamps on your network such as WLED, Govee, Nanoleaf and Hue.'))}
</section>

<section class="try curve"><div class="wrap">
  <div class="tell"><h2>${t('Draw a fan curve')}</h2><p>${t('Drag the points and watch the fan. It follows the temperature of a graphics card in a game.')}</p>
    <label class="switch"><input type="checkbox" data-lost><span>${t('Let the sensor fail')}</span></label>${more('cooling', 'More about cooling')}</div>
  <div class="plot"><svg viewBox="0 0 640 372" role="group" aria-label="${t('Fan curve')}"></svg></div>
  <div class="turning"><svg viewBox="-60 -60 120 120" aria-hidden="true"><rect class="d-body" x="-59" y="-59" width="118" height="118" rx="7"/><circle class="d-panel" r="55"/><g class="blades">${Array.from({ length: 9 }, (_, i) => `<path class="d-detail" transform="rotate(${i * 40})" d="M-7-19C-13-31-14-44-6-53A53.500 53.500 0 0 1 15-51C7-42 5-31 7-19Z"/>`).join('')}</g><circle class="d-body" r="21"/></svg><p><b data-rpm>1,180</b> rpm</p></div>
</div></section>

<section class="try play"><div class="wrap">
  <div class="tell"><h2>${t('Numbers over your game')}</h2><p>${t('Choose what it shows and where it sits. The program has the same choices, and more.')}</p>
    <fieldset><legend>${t('What it shows')}</legend>${tick('fps', 'Frame rate', 1)}${tick('graph', 'Frame times', 1)}${tick('gpu', 'Graphics card', 1)}${tick('cpu', 'Processor', 0)}${tick('ram', 'Memory', 0)}${tick('song', 'The song', 0)}</fieldset>
    <fieldset class="where"><legend>${t('Where')}</legend><div class="corners">${[['top_left', 'Top left'], ['top_right', 'Top right'], ['bottom_left', 'Bottom left'], ['bottom_right', 'Bottom right']].map(([id, n], i) => `<label title="${t(n)}"><input type="radio" name="corner" value="${id}"${i ? '' : ' checked'}><span class="vh">${t(n)}</span></label>`).join('')}</div>${tick('line', 'All in one line', 0)}</fieldset>${more('on-screen-display', 'More about the on-screen display')}</div>
  <div class="game" aria-hidden="true">${scene()}<div class="shown"></div></div>
</div></section>

<section class="try shelf"><div class="wrap">
  <div class="tell"><h2>${t('Something for the small screens')}</h2><p>${t('Click a screen to see its next layout. You can change them, or build your own.')}</p>${more('screens', 'More about screens')}</div>
  <div class="screens">${[['round', 'Next layout for the round screen'], ['square', 'Next layout for the square screen'], ['tall', 'Next layout for the tall screen'], ['wide', 'Next layout for the wide screen']].map(([id, n]) => `<button type="button" class="${id}" data-screen="${id}" aria-label="${t(n)}"></button>`).join('')}</div>
</div></section>

<section class="all wrap">
  <header><h2>${t('Everything it does')}</h2></header>
  <ul>${FEATURES.map((f) => `<li><a href="~/${f.id}/">${t(f.name)}</a><span>${t(f.line)}</span></li>`).join('')}</ul>
</section>

<section class="program" id="program">
  <div class="room">
    <header><h2>${t('The program')}</h2><p>${t('This is the real program with pretend devices. Change whatever you like, because nothing can break here.')}</p></header>
    ${program(go, { picture })}
  </div>
</section>

<section class="takes wrap" id="resources">
  <header><h2>${t('What it takes from your PC')}</h2></header>
  <table><thead><tr><td></td>${WHAT.map((x) => `<th>${t(x)}</th>`).join('')}</tr></thead><tbody>${COST.map(([name, what, ...v]) => `<tr><th scope="row"><b>${t(name)}</b>${t(what)}</th>${v.map((x, i) => `<td data-what="${t(WHAT[i])}">${t(x)}</td>`).join('')}</tr>`).join('')}</tbody></table>
  <p>${t('These are rough numbers from a gaming PC with real devices, with recording and debug logging on. Yours can be higher or lower.')}</p>
</section>

<section class="devices wrap" id="devices">
  <header><h2>${t('Does it work with yours?')}</h2><p>${t("Most drivers haven't met the real device yet: those are marked experimental and stay off until you turn them on.")}</p></header>
  <div class="ask"><label>${svg('search')}<span class="vh">${t('Brand or model')}</span><input type="search" placeholder="${t('Brand or model, for example Kraken')}" autocomplete="off" spellcheck="false"></label><p aria-live="polite">&nbsp;</p></div>
  <div class="scroll"><table><thead><tr>${['Device', 'What works', 'Limits', 'State'].map((x) => `<th>${t(x)}</th>`).join('')}</tr></thead><tbody>${"<tr><td>&nbsp;</td><td></td><td></td><td></td></tr>".repeat(8)}</tbody></table></div>
  <p class="missing">${t('Not in the list? {a}Try out how to record it and send it in{/a}, so that somebody can write a driver.', { a: '<a href="~/demo/#/capture" data-try="modules/extensions/capture">', '/a': '</a>' })}</p>
  <p class="fine">${t("Still colours only means that moving effects don't play on it: the device may save every colour it is told, and its memory would wear out. Where only a few changes a second are possible, moving effects look stepped.")} ${t('The {a}notes on single devices{/a} say more.', { a: '<a href="~/docs/device-notes/">', '/a': '</a>' })}</p>
</section>

<section class="get wrap" id="download">
  <header><h2>${t('Download')}</h2><p>${either(`${t('Version {v}', { v: VERSION })}. <a href="${GITHUB}/releases/tag/v${VERSION}">${t("What's new")}</a> <a href="${GITHUB}/releases">${t('All versions')}</a>`, t("Candela isn't out yet. On {a}Discord{/a} you hear when the first public version is there.", { a: `<a href="${DISCORD}">`, '/a': '</a>' }))}</p></header>
  <ul>${[['Windows', '10 and 11, 64-bit', 'Candela-Setup.exe', 'install-windows'], ['Linux', 'x86-64', 'candela-linux-x64.zip', 'install-linux']].map(([os, v, f, u]) => `<li><h3>${os}</h3><p>${t(v)}</p>${either(`<a class="btn" href="${GITHUB}/releases" aria-label="${t('{f} on GitHub', { f })}">${svg('github')}${f}</a>`, '')}<a href="~/docs/${u}/">${t('How to install it')}</a></li>`).join('')}
  <li><h3>macOS</h3><p>${t('11 and later')}</p>${either(`<a class="btn plain" href="~/docs/install-macos/">${t('Build it yourself')}</a><span>${t('There is no download yet')}</span>`, `<a href="~/docs/install-macos/">${t('How to install it')}</a>`)}</li></ul>
  <div class="mind"><h3>${t('Before you install it')}</h3><div>
    <p>${t("Candela controls real hardware, and nearly all of its drivers are experimental: they haven't been tried on the real device yet. You use it at your own risk, and it comes without a warranty. If it runs your pump or fans, watch the temperatures for the first minutes. Overclocking can crash the PC, and the maker of your card may not cover it.")}</p>
    <p>${t("Candela is an independent project. The companies whose devices, programs and games are named here didn't make it, don't endorse it and don't support it. Their names and trademarks belong to them.")}</p>
    <p>${t('By installing Candela you accept the {a}licence{/a} and what the {b}disclaimer{/b} says about liability.', { a: '<a href="~/LICENSE.txt">', '/a': '</a>', b: '<a href="~/docs/disclaimer/">', '/b': '</a>' })}</p></div></div>
</section>

<section class="build">
  <div class="wrap">
    <div><h2>${t('Build on it')}</h2><p>${either(t("Candela is open source, so you can add what's missing. For some things you don't even have to program."), t("The code comes to GitHub with the first public version, so that you can add what's missing. For some things you don't even have to program."))}</p><p class="pair">${either(`<a class="btn plain" href="${GITHUB}">${t('Candela on GitHub')}</a> `, '')}<a class="btn plain" href="${DISCORD}">${t('Candela on Discord')}</a></p></div>
    <ul>${[['#game', 'Connect a game', 'No code, one JSON file'], ['#device', 'Write a driver', "Rust, and the device's protocol"], ['#theme', 'Make a theme', 'One JSON file'], ['structure/', "See how it's built", 'The parts, and the way of a signal']].map(([u, n, what]) => `<li><a href="~/dev/${u}">${t(n)}</a><span>${t(what)}</span></li>`).join('')}</ul>
  </div>
</section>`;
}
