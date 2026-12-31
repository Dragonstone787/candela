// @ts-check
// STAND-IN presets for the demo, until the engine's own (data/animations.json) are
// merged: a few of each group, so the editor's tiles have something to show.

/** @param {string} id @param {string} group @param {string} name @param {number} ms @param {any[]} tracks */
const p = (id, group, name, ms, tracks) => ({ id, group, name, animation: { duration_ms: ms, tracks } });

export const PRESETS = [
  p('heartbeat', 'status', 'Heartbeat', 1200, [{ motion: 'still', colors: ['#2a0402'] }, { motion: 'heartbeat', colors: ['#ff2a10', '#7a0602'] }]),
  p('hit', 'hits', 'Hit', 450, [{ motion: 'flash', colors: ['#ff1e00'] }]),
  p('explosion', 'hits', 'Explosion', 1000, [{ motion: 'burst', colors: ['#ffb020', '#ff3b00'] }, { motion: 'ring', colors: ['#ff6a00'], size: 0.2 }]),
  p('lightning', 'nature', 'Lightning', 800, [{ motion: 'lightning', colors: ['#ffffff', '#6a8cff'] }]),
  p('level_up', 'wins', 'Level up', 1400, [{ motion: 'wipe', colors: ['#2bb7ff'], angle: 270 }, { motion: 'sparkle', colors: ['#ffffff', '#9fe0ff'], start_ms: 600 }]),
  p('victory', 'wins', 'Victory', 2000, [{ motion: 'confetti', colors: ['#ffd400', '#ffffff', '#ff9f00'] }]),
  p('shield_up', 'status', 'Shield up', 1200, [{ motion: 'ring_in', colors: ['#2b7bff'], size: 0.25 }, { motion: 'still', colors: ['#0a2a66'], start_ms: 700, fade_in_ms: 300 }]),
  p('rev_limiter', 'racing', 'Rev limiter', 1000, [{ motion: 'gradient', colors: ['#00d060', '#ffd000', '#ff1000'], area: [{ keys: ['F1', 'F2', 'F3', 'F4', 'F5', 'F6', 'F7', 'F8', 'F9', 'F10', 'F11', 'F12'] }] }, { motion: 'blink', colors: ['#ff0000'], runs: 3, area: [{ keys: ['F11', 'F12'] }] }]),
  p('rain', 'nature', 'Rain', 2000, [{ motion: 'still', colors: ['#020a1c'] }, { motion: 'fall', colors: ['#2b6bff', '#6aa0ff'], size: 0.12 }]),
  p('flames', 'nature', 'Flames', 2000, [{ motion: 'flames', colors: ['#ffe080', '#ff7a00', '#9a1000'] }]),
  p('scanner', 'motion', 'Scanner', 1600, [{ motion: 'scanner', colors: ['#ff1010'], size: 0.12 }]),
  p('aurora', 'calm', 'Aurora', 6000, [{ motion: 'aurora', colors: ['#00ff9c', '#00a0ff', '#7a30ff'] }]),
  p('low_fuel', 'alerts', 'Low fuel', 1000, [{ motion: 'breathe', colors: ['#ff8a00'] }]),
  p('alarm', 'alerts', 'Alarm', 1340, [{ motion: 'alarm', colors: ['#ff0000', '#200000'], runs: 2 }]),
  p('checkered', 'racing', 'Chequered flag', 1000, [{ motion: 'checker', colors: ['#ffffff', '#101010'], size: 0.15 }]),
  p('ocean', 'calm', 'Ocean', 4000, [{ motion: 'water', colors: ['#001a40', '#0060a0', '#20c0e0'] }]),
  p('spin', 'motion', 'Spin', 1500, [{ motion: 'spin', colors: ['#ff2a6d'], size: 0.2 }]),
  p('healing', 'status', 'Healing', 1600, [{ motion: 'pulse', colors: ['#20e070'] }]),
];
