// @ts-check
// The effects' names, descriptions and settings in the language on show (no DOM).
// They come from the service in English (`GET /api/effects`,
// crates/candela-core/src/effects.rs and effect_words.rs); this module knows their
// English and has the other languages' words for it. An effect, a setting or a help
// it doesn't know, a newer service's, shows as it came.
//
// Its words are an area of their own (js/i18n/<language>/effects.js), which
// core.js loads with the catalogue.

import { messages } from './i18n.js';

/** The service's English, by our keys. */
const ENGLISH = {
  solid: 'Solid colour',
  solidText: 'One colour everywhere.',
  colour: 'Colour',
  rainbowWave: 'Rainbow wave',
  rainbowWaveText: 'A rainbow or a palette flowing across every device.',
  speed: 'Speed',
  shape: 'Shape',
  shapeHelp: 'Straight bands, a spiral round a point, or rings out of a point',
  straight: 'Straight',
  spiral: 'Spiral',
  rings: 'Rings',
  waves: 'Waves across canvas',
  scaleHelp: 'How many times the effect fits across your setup',
  'wave.wide': 'One wide wave',
  'wave.once': 'Once across',
  'wave.one': 'One wave',
  'wave.two': 'Two',
  'wave.many': 'Many narrow',
  direction: 'Direction',
  centreAcross: 'Centre across',
  centreAcrossHelp: 'Where the spiral or rings start, 0 = left edge',
  centreDown: 'Centre down',
  centreDownHelp: '0 = top edge',
  palette: 'Palette',
  paletteHelp: 'Pick a palette, or make your own',
  softness: 'Softness',
  softnessHelp: 'Colours flowing into each other, or bands with edges',
  'soft.hard': 'Hard bands',
  'soft.bands': 'Soft bands',
  'soft.flowing': 'Flowing',
  flow: 'Flow',
  flowHelp: 'Even bands, or edges that ripple and bleed like watercolour',
  'flow.even': 'Even',
  'flow.like': 'Like watercolour',
  'flow.wandering': 'Wandering',
  strength: 'Colour strength',
  'strength.white': 'White',
  'strength.pastel': 'Pastel',
  'strength.full': 'Full colour',
  watercolour: 'Watercolour',
  watercolourText: 'Soft blotches of colour drifting into each other.',
  blotch: 'Blotch size',
  blotchHelp: '1 fits about two blotches across the setup',
  'blotch.fine': 'Fine',
  'blotch.medium': 'Medium',
  'blotch.large': 'Large',
  blotchSoftHelp: 'Crisp blotches with darker edges, or colours fully blended',
  'blotch.crisp': 'Crisp',
  'blotch.soft': 'Soft',
  'blotch.blended': 'Blended',
  gradient: 'Gradient',
  gradientText: 'A palette laid across the canvas, optionally scrolling.',
  repeats: 'Repeats',
  spectrum: 'Spectrum cycle',
  spectrumText: 'Everything fades through the colour wheel together.',
  breathing: 'Breathing',
  breathingText: 'Slow fade in and out, stepping through the colours.',
  colours: 'Colours',
  breathLength: 'Breath length',
  lowest: 'Lowest brightness',
  plasma: 'Plasma',
  plasmaText: 'Smooth flowing noise through a palette.',
  detail: 'Detail',
  fire: 'Fire',
  fireText: 'Flames rising from the bottom of the canvas.',
  intensity: 'Intensity',
  intensityHelp: 'Bind to GPU power for a load-reactive fire',
  twinkle: 'Twinkle',
  twinkleText: 'Random sparkles fading out.',
  coloursRandom: 'Colours (empty = random)',
  sparkles: 'Sparkles',
  fadeTime: 'Fade time',
  background: 'Background',
  backgroundHelp: 'Colour behind the effect',
  chase: 'Chase',
  chaseText: 'A comet running along every zone, fan ring or strip.',
  coloursPerZone: 'Colours (per zone)',
  tailLength: 'Tail length',
  howMany: 'How many',
  thereAndBack: 'There and back',
  sweep: 'Sweep',
  sweepText: 'A band of light sweeping across the canvas.',
  width: 'Width',
  tail: 'Tail',
  tailHelp: 'The glow it leaves behind',
  rain: 'Rain',
  rainText: 'Drops falling across your setup, each with a tail.',
  howMuch: 'How much',
  'rain.few': 'A few drops',
  'rain.light': 'Light rain',
  'rain.heavy': 'Downpour',
  gauge: 'Gauge',
  gaugeText: 'A live value from a sensor or game, as a bar or a colour.',
  value: 'Value',
  valueHelp: 'Bind to a sensor or a game value, e.g. GPU temperature 30-90 °C or War Thunder\'s fuel',
  mode: 'Mode',
  fill: 'Fill',
  gaugeDirectionHelp: 'Along each zone: every zone fills from its first LED. Left to right and the others: one bar across all LEDs of this layer. Custom order: as you pick them on the device.',
  along: 'Along each zone',
  leftToRight: 'Left to right',
  rightToLeft: 'Right to left',
  bottomToTop: 'Bottom to top',
  topToBottom: 'Top to bottom',
  customOrder: 'Custom order',
  fillOrder: 'Fill order',
  fillOrderHelp: 'With Custom order: click the LEDs in the order the bar fills them',
  screenAmbience: 'Screen ambience',
  screenAmbienceText: 'LEDs behind a monitor take the colour of its edge.',
  screen: 'Screen',
  screenHelp: 'The monitor to follow',
  ledMap: 'LED map',
  ledMapHelp: 'Which LEDs sit along which screen edge',
  unmapped: 'Unmapped LEDs',
  unmappedHelp: 'From the screen: the screen\'s colour at the LED\'s place on the canvas. Leave to the layers below: this layer leaves them out.',
  fromScreen: 'From the screen',
  leaveBelow: 'Leave to the layers below',
  depth: 'How far in it looks',
  depthHelp: 'How far into the picture each LED looks',
  smoothing: 'Smoothing',
  smoothingHelp: 'Higher is calmer, lower reacts faster',
  blackBars: 'Skip black bars',
  blackBarsHelp: 'Ignore letterbox and pillarbox bars',
  holdBlack: 'Hold on black',
  holdBlackHelp: 'Keep the last colours this long when capture stops, or the picture goes black outside a game',
  thenFade: 'Then fade out',
  thenFadeHelp: 'Fade time after the hold',
  audio: 'Audio',
  audioText: 'Lights to what the PC plays or a microphone hears.',
  audioModeHelp: 'Level: a bar that fills with the loudness. Spectrum: the bands from bass to treble. Pulse: everything lights up with the beat or the loudness.',
  level: 'Level',
  audioSpectrum: 'Spectrum',
  pulse: 'Pulse',
  audioDirectionHelp: 'Along each zone, or across all LEDs of this layer, by where they sit',
  pulseFollows: 'Pulse follows',
  pulseFollowsHelp: 'With Pulse: The beat flashes on every beat, Level follows the loudness',
  beat: 'The beat',
  sensitivity: 'Sensitivity',
  sensitivityHelp: 'Above 1 for quiet sound',
  audioSmoothingHelp: 'How slowly lights fall back',
  riseTime: 'Rise time',
  riseTimeHelp: 'How slowly lights rise',
  limitFlashes: 'Limit flashes',
  limitFlashesHelp: 'At most 3 flashes a second',
  audioBackgroundHelp: 'The unlit part, and everything while there is no sound',
  soundFrom: 'Sound from',
  soundFromHelp: 'What this layer listens to: the choice on the Audio page, or its own device or app',
  flash: 'Flash',
  flashText: 'Everything flashes the colour, then fades out.',
  length: 'Length',
  ripple: 'Ripple',
  rippleText: 'A ring expanding from a point on the canvas.',
  rippleWidthHelp: 'How wide the band of light is',
  startsFrom: 'Starts from',
  pulseText: 'A few smooth pulses.',
  pulses: 'Pulses',
  eachPulse: 'Each pulse',
  strobe: 'Strobe',
  strobeText: 'Hard on/off flashing.',
  flashes: 'Flashes',
  sweepOnceText: 'One band of light crossing the canvas.',
  steady: 'Steady colour',
  steadyText: 'The colour stays on, with a short fade in and out.',
  steadyLengthHelp: 'How long it stays on, unless it stays on while the event lasts',
  fade: 'Fade',
  fadeHelp: 'How long it takes to fade in and out',
  animation: 'Animation',
  animationText: 'One of your animations, or one from the library.',
  round: 'Round',
  roundHelp: 'How long one round lasts',
  rest: 'Rest',
  restHelp: 'The rest between two rounds while it holds',
  tracks: 'Tracks',
  tracksHelp: '1 to 8 motions drawn over each other, the first at the bottom',
  'palette.rainbow': 'Rainbow',
  'palette.heat': 'Heat',
  'palette.ocean': 'Ocean',
  'palette.forest': 'Forest',
  'palette.lava': 'Lava',
  'palette.sunset': 'Sunset',
  'palette.ice': 'Ice',
  'palette.neon': 'Neon',
  'palette.party': 'Party',
  'palette.toxic': 'Toxic',
  'palette.gold': 'Gold',
};
const t = messages('effects.catalogue', ENGLISH);

/** The key of each English text. @type {Map<string, keyof typeof ENGLISH>} */
const keys = new Map(Object.entries(ENGLISH).map(([key, english]) => [english, /** @type {any} */ (key)]));

/**
 * A text of the catalogue in the language on show: a name, a description, a
 * setting's label or help, a choice, a mark along a slider, a palette's name.
 * @param {string} text @returns {string}
 */
export function effectText(text) {
  const key = keys.get(text);
  return key ? t(key) : text;
}

/** Every English text there are words for, for the tests. */
export const englishTexts = () => Object.values(ENGLISH);

/** @param {any} text */
const said = (text) => (typeof text === 'string' ? effectText(text) : text);
/** @param {unknown} list @param {(x: any) => any} f */
const each = (list, f) => (Array.isArray(list) ? list.map(f) : list);

/** One effect or reaction; `en` keeps an English name, which layers are saved with and code goes by. @param {any} e */
const effect = (e) => (e && typeof e === 'object' ? {
  ...e, en: e.name, name: said(e.name), description: said(e.description),
  params: each(e.params, (p) => ({
    ...p, en: p.label, label: said(p.label), help: said(p.help),
    ...(p.option_labels && { option_labels: each(p.option_labels, said) }),
    ...(p.marks && { marks: each(p.marks, ([at, words]) => [at, said(words)]) }),
  })),
} : e);

/**
 * The catalogue (`GET /api/effects`) in the language on show.
 * @template T @param {T} data @returns {T}
 */
export function catalogueWords(data) {
  const d = /** @type {any} */ (data);
  if (!d || typeof d !== 'object' || Array.isArray(d)) return data;
  return { ...d, effects: each(d.effects, effect), reactions: each(d.reactions, effect) };
}
