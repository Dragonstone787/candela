import { DISCORD, GITHUB, either, esc } from '../lib.mjs';
import { tree } from './article.mjs';
import { crates, web } from '../structure.mjs';
import { svg } from './layout.mjs';
import { language, t as say } from '../i18n.mjs';

// What people add to Candela, and the files it takes.
const D = 'crates/candela-daemon/src/';
const ADD = [
  ['game', 'A game', 'No code', 'dev/games/adapter-tutorial/', 'Your settings folder', [['+', 'adapters/my_game.json']], ['Find out what the game publishes', 'Pick the signals', 'Say what counts as an event', 'Choose the reactions'], "If a game publishes its data, you can connect it with one JSON file. The tutorial comes with a small script that plays a game, so you don't need a real one to start."],
  ['fan', 'A fan or a strip', 'No code', 'dev/devices/device-rules-and-components/', 'Your settings folder', [['+', 'components/my_fan.json'], ['+', 'devices/my_controller.json']], ['Count the LEDs', 'Find out their order', 'Choose a shape', 'Test it on a port'], "If your fan or strip isn't in the list, describe where its LEDs sit. A second small file tells Candela that a USB device with an unknown id works like one it knows."],
  ['device', 'A device', 'Rust', 'dev/devices/a-new-driver/', 'The repository', [['+', 'crates/candela-drivers/src/my_device.rs'], ['~', 'crates/candela-drivers/src/lib.rs'], ['~', 'crates/candela-drivers/src/descriptors.rs'], ['~', D + 'modules.rs'], ['~', D + 'web.rs']], ['Describe the protocol', 'Name the USB ids', 'Write the messages and the gate', 'Add the four entries', 'Test it with a pretend device'], 'A driver turns colours and speeds into the bytes a device understands. You need some Rust but not the device: the guide goes through a complete driver for a CPU cooler that nobody here had either.'],
  ['theme', 'A theme', 'No code', 'dev/themes/', 'One file, anywhere', [['+', 'night-shift.json']], ['Start from three colours', 'Add it under Appearance', 'Check the contrast'], 'A theme is an ordinary VS Code colour theme. Take one you like, or write a few colours into a JSON file.'],
  ['language', 'A language', 'Some JavaScript', 'dev/translations/', 'The repository', [['+', 'web/js/i18n/nl/…'], ['~', 'web/js/lib/i18n.js'], ['~', 'web/index.html'], ['~', D + 'web/assets.rs'], ['~', D + 'alerts/words.rs'], ['~', D + 'quick/words.rs'], ['~', D + 'osd/words.rs']], ['Add the language to the list', 'Translate each area', 'Add the words of the service', 'Run the check'], 'The program speaks five languages, and all but English were translated with AI. A corrected sentence helps just as much as a new language.'],
  ['page', 'A page of the program', 'JavaScript', 'dev/website/', 'The repository', [['+', 'web/js/pages/my-page.js'], ['~', 'web/js/main.js'], ['~', 'web/js/shell/pages.js'], ['~', 'web/js/shell/words.js'], ['~', D + 'web/assets.rs']], ['Write the module', 'Register the page', 'Give it a place in the navigation', 'List the file'], 'The window is a website made of plain JavaScript, without a build step. You change a file, reload, and see it.'],
  ['maker', 'Your own products', 'Rust, for makers', 'dev/makers/', 'A repository of your own', [['+', 'maker.json'], ['+', 'src/hub.rs'], ['+', 'practice/my-hub.json']], ['Copy the example', 'Describe your products', 'Write the module', 'Try it on a practice device', 'Sign the package'], 'You keep your own repository and publish a signed package there. Candela downloads it and drives your devices with your code.'],
];

export function devHome() {
  return `<div class="intro"><h1>Developer documentation</h1><p>How Candela is built, and how to add something to it. ${either(`The code is <a href="${GITHUB}">on GitHub</a>.`, `The code comes to GitHub with the first public version. Until then you can ask on <a href="${DISCORD}">Discord</a>.`)}</p>${language() === 'en' ? '' : `<p class="only" lang="${language()}">${say('The developer documentation is in English only.')}</p>`}</div>
<h2 id="add">What do you want to add?</h2>
<div class="add">
  <div class="kinds" role="tablist" aria-orientation="vertical" aria-label="What to add">${ADD.map(([id, t, need], i) => `<button type="button" role="tab" id="a-${id}" data-hash="${id}" aria-controls="x-${id}" aria-selected="${!i}"${i ? ' tabindex="-1"' : ''}><b>${t}</b><span>${need}</span></button>`).join('')}</div>
  <div class="stack">${ADD.map(([id, t, , url, place, files, steps, what], i) => `<div class="how" role="tabpanel" id="x-${id}" aria-labelledby="a-${id}"${i ? ' data-off' : ''}>
    <p>${what}</p>
    <div class="two"><div><h3>What you do</h3><ol>${steps.map((s) => `<li>${esc(s)}</li>`).join('')}</ol></div><div><h3>${place}</h3>${tree(files)}</div></div>
    <p><a class="btn" href="~/${url}">Open the guide</a></p></div>`).join('')}</div>
</div>
<div class="index"><section><h2>Get going</h2><ul>${[['Building', 'building', 'From a clone to a running Candela'], ['Testing', 'testing', 'What to run after which change'], ['Fake devices', 'fake-devices', 'Work without owning the hardware'], ['Releasing', 'releasing', 'For whoever publishes a version']].map(([t, u, what]) => `<li><a href="~/dev/${u}/">${t}</a><span>${what}</span></li>`).join('')}</ul></section>
<section><h2>Understand it</h2><ul>${[['Structure', 'structure', 'The parts, and the way of a signal'], ['The service while it runs', 'service', 'What starts when, and what happens in trouble'], ['Safety rules', 'devices/safety-rules', 'What a driver must never do'], ['HTTP API', 'api', 'For your own scripts and programs']].map(([t, u, what]) => `<li><a href="~/dev/${u}/">${t}</a><span>${what}</span></li>`).join('')}</ul></section></div>`;
}

// The map: where each part stands (column, row, rows), its crates, and the page about it.
const NODES = {
  sound: ['Sound and screen', 1, 1, 1, ['candela-audio', 'candela-screen'], 'dev/api/sound/'], games: ['Games', 1, 2, 2, ['candela-games', 'candela-chroma', 'candela-logiled', 'candela-lightfx'], 'dev/games/overview/'], sensors: ['Sensors', 1, 4, 1, ['candela-sensors'], 'dev/api/sensors/'], clients: ['Browser, tray app, phone, scripts', 1, 6, 1, [], 'dev/api/'],
  bus: ['Signal bus', 2, 2, 4, ['candela-core'], 'dev/api/signals/'], engine: ['Lighting engine', 3, 1, 3, ['candela-core'], 'dev/api/scene/'], fans: ['Fan control', 3, 4, 1, ['candela-daemon'], 'dev/api/fans/'], api: ['HTTP API and web page', 3, 6, 1, ['candela-daemon'], 'dev/api/'],
  net: ['Network lights', 4, 1, 1, ['candela-net', 'candela-openrgb'], 'dev/api/network-lights/'], ram: ['RAM and graphics cards', 4, 2, 1, ['candela-smbus', 'candela-gpu'], 'dev/card-bus/'], usb: ['USB lights and fans', 4, 3, 2, ['candela-drivers'], 'dev/devices/overview/'], lcd: ['LCD screens', 4, 5, 1, ['candela-lcd'], 'dev/devices/lcd-screens/'],
};
const ABOUT = {
  sound: `Listens to what the PC plays and reads the colours of your monitor, but only while an effect needs it. The volume, the song playing and Wave Link are in here too.`,
  games: `An adapter asks a game for its data, takes out the numbers it needs and puts them on the signal bus. The three small libraries stand in for Razer's, Logitech's and Alienware's, for games that light devices themselves.`,
  sensors: `Reads temperatures, loads and fan speeds, usually once a second. The motherboard's fan headers are in here too.`,
  clients: `Everything you control Candela with is a client, also its own window. What the window can do, a script can do too.`,
  bus: `Every value from games and sensors lands here under a name, such as <code>game.speed</code>. If nobody renews it, it is gone, so a crashed game can't leave a light on.`,
  engine: `Draws the layers on one canvas on which every device has its place, 60 times a second. When nothing moves, it waits.`,
  fans: `Works out the speeds from the curves and watches the temperature limits. If it goes silent for ten seconds, each device's thread sets its fans to full speed. If all of Candela stops, a second small process does it.`,
  api: `Answers the window, your phone and scripts. The web page itself is built into the program. Other devices have to be paired first.`,
  net: `WLED, Hue, Govee, Nanoleaf and others. OpenRGB servers are here too, and only used if you add one.`,
  ram: `They share their bus with other parts of the PC, so there are strict rules for what may be written. On Windows, the calls to NVIDIA's driver run in a process of their own.`,
  usb: `Each device has a thread of its own, and only that one talks to it. A slow device finds the newest picture waiting, not a queue of old ones.`,
  lcd: `Draws the dashboards and sends them to the screens as pictures, with one thread for each screen.`,
};
const WIRES = [['games', 'bus'], ['sensors', 'bus'], ['sound', 'engine'], ['bus', 'engine'], ['bus', 'fans'], ['bus', 'lcd'], ['engine', 'usb'], ['engine', 'ram'], ['engine', 'net'], ['fans', 'usb'], ['clients', 'api'], ['api', 'engine']];
const WAY = [
  ['A source reads a value', 'candela-core/src/signals.rs', 'games bus', 'games-bus'], ['The engine draws a frame', 'candela-core/src/engine.rs', 'bus engine', 'bus-engine'], ['Reactions come on top', 'candela-core/src/reactions.rs', 'engine', ''],
  ['Colours are fitted to the device', 'candela-core/src/output.rs', 'engine', ''], ['The device gets its frame', 'candela-daemon/src/render.rs', 'engine usb', 'engine-usb'], ['Its own thread sends it', 'candela-daemon/src/devices/worker.rs', 'usb', ''],
];
const num = (n) => n.toLocaleString('en');

export function structure() {
  const all = crates(), by = Object.fromEntries(all.map((c) => [c.name, c])), max = all[0].lines, js = web();
  return `<h1>Structure</h1><p class="first">Candela is one program that runs in the background. It drives the hardware, draws the lighting and serves the page you control it with. The window, the tray app and your phone are all clients of it.</p>
<h2 id="the-way-of-a-signal">The way of a signal</h2>
<div class="way"><button type="button" class="tool" data-step="-1" aria-label="One step back">${svg('left')}</button><ol>${WAY.map(([t, f, n, w], i) => `<li><button type="button" data-nodes="${n}" data-wires="${w}"${i ? '' : ' aria-current="step"'}><b>${t}</b><code title="crates/${f}">${f.split('/').pop()}</code></button></li>`).join('')}</ol><button type="button" class="tool" data-step="1" aria-label="One step on">${svg('right')}</button></div>
<div class="map" data-wires='${JSON.stringify(WIRES)}'><svg aria-hidden="true"></svg>
<p style="grid-area:1/1">Comes in</p><p style="grid-area:1/2/2/4">The service</p><p style="grid-area:1/4">Goes out</p>
${Object.entries(NODES).map(([id, [t, c, r, n, cs]]) => `<button type="button" data-node="${id}" style="grid-area:${r + 1}/${c}/${r + 1 + n}" aria-pressed="false"><b>${t}</b>${cs.map((x) => `<code>${x.replace('candela-', '')}</code>`).join('')}</button>`).join('')}</div>
<div class="stack">${Object.entries(NODES).map(([id, [t, , , , cs, url]]) => `<div class="part" data-part="${id}"${id === 'games' ? '' : ' data-off'}><h3>${t}</h3><p>${ABOUT[id]} <a href="~/${url}">Read more</a></p>${cs.length ? `<dl>${cs.map((x) => `<div><dt><code>crates/${x}</code></dt><dd>${esc(by[x].role)}, ${num(by[x].lines)} lines${by[x].deps.length ? `, uses ${by[x].deps.map((d) => `<code>${d.replace('candela-', '')}</code>`).join(' ')}` : ''}</dd></div>`).join('')}</dl>` : ''}</div>`).join('')}</div>
<h2 id="all-crates">All crates</h2><p>A crate is Rust's word for a package. <code>candela-core</code> knows none of the others, and <code>candela-daemon</code> knows nearly all of them.</p>
<div class="scroll"><table class="crates"><thead><tr><th>In <code>crates/</code></th><th>What it is</th><th>Lines of Rust</th><th>Uses</th></tr></thead><tbody>${all.map((c) => `<tr><td><code>${c.name}</code></td><td>${esc(c.role)}</td><td><span class="bar" style="--w:${(c.lines / max * 100).toFixed(1)}%">${num(c.lines)}</span></td><td>${c.deps.length > 6 ? `${c.deps.length} others` : c.deps.map((d) => d.replace('candela-', '')).join(', ')}</td></tr>`).join('')}</tbody></table></div>
<h2 id="other-folders">Other folders</h2>
<div class="scroll"><table><tbody>${[['web/', `The web page, ${num(js)} lines of JavaScript`], ['app/candela-app', 'The tray app and the window for Windows'], ['app/candela-setup', 'The installer'], ['integrations/', 'A plugin for the Stream Deck app'], ['makers/example', "A manufacturer's package to copy"], ['docs/', 'These pages'], ['fuzz/', 'Fuzzing of the parsers']].map(([f, t]) => `<tr><td><code>${f}</code></td><td>${t}</td></tr>`).join('')}</tbody></table></div>
<h2 id="threads">Threads</h2><p>Candela uses plain threads that may block, and only the web server is asynchronous. <code>render</code> draws the frames, every device has its own, and others read the sensors, run the fan curves and notice programs and plugs. If a driver breaks, its device starts again after a pause and everything else goes on.</p><p>Never hold a lock while you talk to hardware or the network. More is in <a href="~/dev/service/">The service while it runs</a>.</p>
<h2 id="where-settings-live">Where settings live</h2><p>Your setup is one file, <code>config.json</code>, in <code>%APPDATA%\\candela</code> on Windows and <code>~/.config/candela</code> on Linux. Your own adapters, components, device rules and themes are in folders next to it. One thread writes the file, about 0.3 seconds after a change, and keeps a copy of the last good one.</p><p>In the code, one structure holds it all: <code>Config</code> in <code>candela-daemon/src/config.rs</code>. Every field has a default, so an old file always loads.</p>
<p>The rest of the tour, with the places in the code, is in ${either(`<a href="${GITHUB}/blob/main/docs/develop/architecture.md">architecture.md</a>`, '<code>docs/develop/architecture.md</code>')}.</p>`;
}
