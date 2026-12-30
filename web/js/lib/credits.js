// @ts-check
// The projects whose work is in Candela, for Settings › About: their names as they
// write them, their licences and pages. Each has its section in
// THIRD-PARTY-NOTICES.md (or crates/candela-lcd/NOTICE), which says what was taken
// from it; test/credits.test.js keeps the two together.

/** @typedef {{ name: string, licence: string, url: string }} Credit */

/** @param {string} name @param {string} licence @param {string} url @returns {Credit} */
const c = (name, licence, url) => ({ name, licence, url });

/** @type {Record<'devices' | 'sound' | 'look' | 'beside', readonly Credit[]>} */
export const CREDITS = {
  devices: [
    c('ADL SDK', 'MIT', 'https://github.com/GPUOpen-LibrariesAndSDKs/display-library'),
    c('ADLX SDK', 'MIT', 'https://github.com/GPUOpen-LibrariesAndSDKs/ADLX'),
    c('eh-fifty', 'MIT', 'https://github.com/tdryer/eh-fifty'),
    c('FanControl.LianLi', 'MIT', 'https://github.com/lewisgibson/FanControl.LianLi'),
    c('Hyperion.ng', 'MIT', 'https://github.com/hyperion-project/hyperion.ng'),
    c('HyperHeadset', 'MIT', 'https://github.com/LennardKittner/HyperHeadset'),
    c('lian-li-linux', 'MIT', 'https://github.com/sgtaziz/lian-li-linux'),
    c('LianLi_HydroShift_LCD_RGB', 'MIT', 'https://github.com/Toufik1247/LianLi_HydroShift_LCD_RGB'),
    c('libratbag', 'MIT', 'https://github.com/libratbag/libratbag'),
    c('linux-thermalright-lcd-control', 'Apache 2.0', 'https://github.com/rejeb/linux-thermalright-lcd-control'),
    c('msi-perkeyrgb', 'MIT', 'https://github.com/Askannz/msi-perkeyrgb'),
    c('NVAPI', 'MIT', 'https://github.com/NVIDIA/nvapi'),
    c('nvidia_FE_lighting', 'MIT', 'https://github.com/intel00000/nvidia_FE_lighting'),
    c('pa120-lite', 'MIT', 'https://github.com/jinting1996/pa120-lite'),
    c('python-elgato', 'MIT', 'https://github.com/frenck/python-elgato'),
    c('SDL', 'zlib', 'https://github.com/libsdl-org/SDL'),
    c('tinyuz', 'MIT', 'https://github.com/sisong/tinyuz'),
    c('trcc-linux', 'MIT', 'https://github.com/farhanlhsn/trcc-linux'),
    c('uni-sync', 'MIT', 'https://github.com/EightB1ts/uni-sync'),
  ],
  sound: [
    c('Android', 'Apache 2.0', 'https://github.com/aosp-mirror/platform_frameworks_base'),
    c('CChromaEditor', 'MIT', 'https://github.com/razerofficial/CChromaEditor'),
    c('DeepFilterNet', 'MIT', 'https://github.com/Rikorose/DeepFilterNet'),
    c('EarTrumpet', 'MIT', 'https://github.com/File-New-Project/EarTrumpet'),
    c('Firefox OS', 'Apache 2.0', 'https://github.com/mozilla-b2g/gaia'),
    c('Material Design', 'CC BY 4.0', 'https://material.io/design/sound/sound-resources.html'),
    c('ThunderTac', 'Apache 2.0', 'https://github.com/diVineProportion/ThunderTac'),
    c('wavelink-ts', 'MIT', 'https://github.com/Raphiiko/wavelink-ts'),
    c('WaveLink-Bridge', 'MIT', 'https://github.com/kickfireice/WaveLink-Bridge'),
    c('WaveLink.Client', 'MIT', 'https://github.com/Agash/WaveLink.Client'),
    c('WaveLinkAdapter', 'MIT', 'https://github.com/Nekit678/WaveLinkAdapter'),
  ],
  look: [
    c('Barlow', 'OFL 1.1', 'https://github.com/jpt/barlow'),
    c('Catppuccin', 'MIT', 'https://github.com/catppuccin/vscode'),
    c('Dracula', 'MIT', 'https://github.com/dracula/visual-studio-code'),
    c('GitHub theme', 'MIT', 'https://github.com/primer/github-vscode-theme'),
    c('Gruvbox', 'MIT', 'https://github.com/jdinhify/vscode-theme-gruvbox'),
    c('Lit', 'BSD 3-Clause', 'https://lit.dev'),
    c('Nord', 'MIT', 'https://github.com/nordtheme/visual-studio-code'),
    c('One Dark Pro', 'MIT', 'https://github.com/Binaryify/OneDark-Pro'),
    c('Preact Signals', 'MIT', 'https://github.com/preactjs/signals'),
    c('Rosé Pine', 'MIT', 'https://github.com/rose-pine/vscode'),
    c('Solarized', 'MIT', 'https://github.com/microsoft/vscode'),
    c('T3 Code', 'MIT', 'https://github.com/pingdotgg/t3code'),
    c('Tokyo Night', 'MIT', 'https://github.com/tokyo-night/tokyo-night-vscode-theme'),
  ],
  // Files of their own in the package for Windows, not parts of Candela's programs.
  beside: [
    c('PawnIO.Modules', 'LGPL 2.1', 'https://github.com/namazso/PawnIO.Modules'),
    c('WebView2', 'BSD 3-Clause', 'https://developer.microsoft.com/microsoft-edge/webview2/'),
    c('X870E-LCD-Tool', 'GPL 3.0', 'https://github.com/FireRat666/X870E-LCD-Tool'),
  ],
};

/**
 * Projects Candela learned from how devices behave, without taking code from them:
 * the ones most of its drivers name (THIRD-PARTY-NOTICES.md, "Read for facts only",
 * has them all).
 */
export const THANKS = Object.freeze([
  'alien-tools', 'Arctis Sound Manager', 'ckb-next', 'FanControl.CorsairLink', 'G-Helper', 'ggoled', 'HeadsetControl', 'L5P-Keyboard-RGB',
  'Lenovo Legion Toolkit', 'libwootility', 'Linux', 'Linux Arctis Manager', 'liquidctl', 'OpenLinkHub', 'OpenRazer', 'OpenRGB', 'PCI ID Repository',
  'Polychromatic', 'QMK', 'rivalcfg', 'SignalRGB', 'Solaar', 'VIA',
]);

/**
 * The parts of THIRD-PARTY-LICENSES.txt, which rules of 79 dashes or equals signs
 * divide: each with its first line as its title. The heading of a group of parts
 * has no text of its own and is left out.
 * @param {string} all @returns {{ title: string, text: string }[]}
 */
export const partsOf = (all) => all.split(/^(?:-{79}|={79})$/m).map((p) => p.trim()).filter((p) => p.includes('\n'))
  .map((p) => ({ title: p.slice(0, p.indexOf('\n')).replace(/:$/, ''), text: p }));
