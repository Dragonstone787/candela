// @ts-check
// What the service says about graphics cards, in the language on show. It writes these
// texts in English: a fixed one (a tuning rule, a step of the test, why a control is
// missing) is looked up by its English in the area `service`, and a sentence with a
// name or a number in it by the message here that says the same; a list by its parts. A text neither knows,
// a newer service's or a driver's own words, stays in English.

import { formatNumber, language, messages, said, served } from './i18n.js';

messages('performance.said', {
  // Stock clocks put back by themselves (gpu/stock_back.rs): the note's heading, and after what.
  'stock.back': 'Stock clocks are back after {why}; apply again?',
  'stock.voltage': 'Stock clocks are back: the voltage went above what this card uses at stock',
  'stock.asked': 'Stock clocks are back: you asked for it (GPU to stock); apply again?',
  'stock.notTuning': 'Stock clocks couldn\'t be put back after the automatic tuning: Candela tries again; reset the card if they don\'t come back',
  'stock.not': 'Stock clocks couldn\'t be put back after {why}',
  'after.reset': 'a driver reset',
  'after.lost': 'the card was lost',
  'after.wake': 'the PC woke from sleep',
  'after.stopped': 'Candela stopped without a clean end',
  'after.down': 'the PC went down with tuned values on',
  'after.voltage': 'the voltage went above what this card uses at stock',
  'after.install': 'a driver install',
  'after.restart': 'the card went away and came back',
  'after.asked': 'you asked for stock (GPU to stock)',
  'made.preset': 'Preset {preset} was made with another driver or card ({diff}): apply them anyway?',
  'made.yours': 'Your values were made with another driver or card ({diff}): apply them anyway?',
  'voltageLeft': 'The core voltage is left as it is: this driver states no stock value for it, so Candela can\'t put it back. Reset it in AMD Software (its own reset of the tuning)',
  'voltageLeft.clocks': 'The core voltage is left as it is: this driver states no stock value for it, so Candela can\'t put it back. Reset it in AMD Software (its own reset of the tuning). The lowered {whyClock} is left too, as the voltage may be lowered for it',
  'noStockValue': 'the card states no stock value for the {why}',
  'notAfterSleep': 'Apply again after sleep didn\'t apply your values: {why}',
  // Apply at start, switched off or left out (gpu/start_guard.rs, gpu.rs).
  'start.went': 'the PC went down (a crash, a freeze or a power cut) within {s} s after Candela applied your GPU values at start',
  'start.times': 'the PC went down without a clean end {n} times after Candela applied your GPU values at start (a crash, a freeze or a power cut each time)',
  'start.after': '{why} within {s} s after Candela applied your GPU values at start',
  'start.afterSleep': '{why} within {s} s after Candela applied your GPU values again after sleep',
  'start.flag': 'Candela was started with --no-gpu-apply',
  'start.file': 'the file {file} is there (delete it to apply GPU values at start again)',
  'start.switch': 'the start switch is on: {why}',
  'start.switchIn': 'the start switch is on ({why})',
  'start.unclean': 'the PC didn\'t shut down cleanly while your GPU values were applied (a crash, a freeze or a power cut), so Candela didn\'t apply them at this start. If they made it crash, change them before you apply them again; otherwise they are applied again at the next start',
  'start.tuning': 'the last automatic tuning didn\'t end (Candela or the PC stopped while it ran), so Candela started on stock values; your values are applied again at the next start',
  'start.made': 'they were made with another driver or card ({diff})',
  'start.disk': 'the cards couldn\'t be noted on disk for the crash check ({error})',
  'start.whole': 'the driver didn\'t take them whole, so none of them is applied',
  'start.gone': 'the card wasn\'t found',
  'sleep.off': 'Apply again after sleep was switched off',
  'sleep.start': 'they weren\'t applied at this start either ({why})',
  'sleep.profile': 'a profile\'s preset was on this card, not your saved values',
  'sleep.tuning': 'the automatic tuning runs on this card',
  'sleep.none': 'no values are saved for this card',
  'sleep.refused': 'the card didn\'t take them',
  'sleep.not': 'After the PC woke from sleep your values weren\'t applied again: see the card\'s note',
  'sleep.done': 'After the PC woke from sleep, stock clocks went back on {cards} and your saved values were applied again',
  // A profile's preset that isn't applied (gpu/profile.rs, gpu/presets.rs).
  'profile.crashed': 'the PC didn\'t shut down cleanly while GPU values were applied (a crash, a freeze or a power cut), so profiles don\'t change this card until you apply values on the Performance page, or Candela starts again',
  'profile.waiting': 'a change on the Performance page waits to be kept or undone',
  'profile.stock': 'stock clocks were put back on this card after a driver reset or wake: apply the values again or keep stock on the Performance page first',
  'profile.driver': 'the values were made with another driver or card: answer on the Performance page first (apply anyway, re-run the confirmation or keep stock)',
  'profile.switch': 'the start switch is on ({why}): profiles apply no GPU values until Candela starts without it',
  // A control that can't be changed (candela-gpu/src/tuning.rs).
  'control.refused': 'The driver refused the last change: {why}',
  'control.none': 'This card\'s driver has no {why} setting',
  'control.fixed': 'This card\'s {why} is fixed at {value}',
  'control.didnt': '{why}: the card didn\'t take it',
  'control.reads': '{why}: the card reads {have} after {want} was written',
  'name.power': 'power limit',
  'name.tdc': 'current limit (TDC)',
  'name.voltage': 'core voltage',
  'name.coreMin': 'minimum core clock',
  'name.coreOffset': 'core clock offset',
  'name.coreMax': 'core clock limit',
  'name.memOffset': 'memory clock offset',
  'name.tempTarget': 'target temperature',
  'name.zeroRpm': 'zero RPM',
  'name.fanMin': 'minimum fan speed',
  'name.fanTarget': 'target fan speed',
  'name.acoustic': 'fan acoustic limit',
  // The automatic tuning (gpu_tune.rs, gpu_tune/).
  'tune.foreign': '{name} has values Candela didn\'t set ({values}): another tuning tool (MSI Afterburner, ASUS GPU Tweak, the vendor\'s app) may keep them. A search measures the card at stock first, so reset them in that tool and switch its "apply at start" off, or let Candela put stock first.',
  'tune.putting': 'The last automatic tuning of {card} didn\'t end (Candela or the PC stopped with {values} on the card): Candela is putting the stock values back and didn\'t apply saved values at this start.',
  'tune.put': 'The last automatic tuning of {card} didn\'t end (Candela or the PC stopped with {values} on the card): Candela put the stock values back and didn\'t apply saved values at this start. They are applied again at the next start.',
  'tune.gone': 'The last automatic tuning of {card} didn\'t end (Candela or the PC stopped with {values} on the card). That card isn\'t listed any more, so there was nothing to put back. Saved values weren\'t applied at this start; they are applied again at the next start.',
  'tune.notPut': 'The last automatic tuning of {card} didn\'t end (Candela or the PC stopped with {values} on the card), and the stock values couldn\'t be put back ({error}): reset the card on the Performance page. Saved values weren\'t applied at this start, and Candela tries stock again at the next start.',
  'tune.crashedAt': 'The card crashed at {clock} MHz, {voltage} mV while the "{whyGoal}" values were applied ({whyCrash}). Lower the {whySetting} from {from} to {to}?',
  'tune.crashedClock': 'The card crashed at {clock} MHz while the "{whyGoal}" values were applied ({whyCrash}). Lower the {whySetting} from {from} to {to}?',
  'tune.crashed': 'The card crashed while the "{whyGoal}" values were applied ({whyCrash}). Lower the {whySetting} from {from} to {to}?',
  'tune.nothing': 'this card offers nothing "{whyGoal}" can move',
  'tune.memoryHeat': 'this card\'s memory temperature can\'t be read, so "{whyGoal}" can\'t raise its memory clock (the memory heat stop couldn\'t fire), and it has nothing else to move',
  'heat.all': 'Heat stops: the GPU at {core} °C, the hot spot at {hot} °C, the memory at {memory} °C.',
  'heat.noMemory': 'Heat stops: the GPU at {core} °C, the hot spot at {hot} °C. This card doesn\'t report its memory temperature, so that stop can\'t fire.',
  'heat.noHotspot': 'Heat stops: the GPU at {core} °C, the memory at {memory} °C. This card doesn\'t report its hot spot temperature, so that stop can\'t fire.',
  'heat.coreOnly': 'Heat stops: the GPU at {core} °C. This card doesn\'t report its hot spot and memory temperatures, so those stops can\'t fire.',
  'tune.volts': 'The voltage went above what this card uses at stock: {whyReading}.',
  'tune.voltsPut': 'the voltage went above what this card uses at stock ({whyReading}): Candela put stock back at once and stopped',
  'tune.voltsNotPut': 'the voltage went above what this card uses at stock ({whyReading}), and the stock values couldn\'t be put back ({error})',
  'tune.voltsTried': 'the voltage went above stock: {whyReading}',
  'tune.voltsCore': 'The core can\'t be faster at stock voltage: {whyReading}.',
  'tune.voltsEdge': 'The {whySetting} stops below {value}: there the card ran at more voltage than at stock ({whyReading}).',
  'tune.voltsHeld': 'Every reading with tuned values on the card was held against what it used at stock: at most {mv} mV ({count} readings), with {tolerance} mV of tolerance.',
  'tune.voltsMost': 'at stock this card used at most {mv} mV',
  'tune.limitPut': '{reading}. The driver didn\'t hold the clock limit, so the offset ran the card faster instead of at less voltage; nothing from this search is offered: Candela put stock back at once and stopped',
  'tune.limitNotPut': '{reading}. The driver didn\'t hold the clock limit, so the offset ran the card faster instead of at less voltage; nothing from this search is offered, and the stock values couldn\'t be put back ({error})',
  'tune.left': 'the stock values couldn\'t be put back ({error}): Candela keeps trying for a while; if they don\'t come back, reset the card on the Performance page',
  'tune.noRoom': 'No value beyond stock held: this card has no room for "{whyGoal}".',
  'tune.stockOnce': 'Stock couldn\'t be measured again after the result ({why}), so the gain compares the result with the one stock measurement from before the search, when the card was cooler.',
  'tune.boundSearch': 'The search stopped at {whyValue}, as far as this search goes, with nothing failed: this card\'s edge wasn\'t found, so the result stays well short of that value.',
  'tune.boundDriver': 'The search stopped at {whyValue}, the end of the driver\'s range, with nothing failed: this card\'s edge wasn\'t found, so the result stays well short of that value.',
  'tune.boundVolts': 'The search stopped at {whyValue}, where its voltage was {n} % below stock\'s, with nothing failed: this card\'s edge wasn\'t found, so the result stays well short of that value.',
  'tune.capped': 'The short checks passed up to {whyValue}, but a game runs for hours: the result uses at most {n} % less voltage than stock.',
  'tune.unread': 'the card\'s {whyWhat} couldn\'t be read for {n} s, and a search needs it',
  'tune.unreadStart': 'Not started: the card\'s {whyWhat} can\'t be read now, and a search needs its power, clock and temperature',
  'read.power': 'power',
  'read.clock': 'clock',
  'read.temp': 'temperature',
  'read.volts': 'voltage',
  'read.pins': 'power plug\'s currents',
  'read.powerClock': 'power and clock',
  'read.powerTemp': 'power and temperature',
  'read.clockTemp': 'clock and temperature',
  'read.all': 'power, clock and temperature',
  'tune.memoryNot': 'The memory clock wasn\'t raised: the memory check failed before it was ({why}).',
  'tune.gameNot': 'The game step didn\'t run: {why}.',
  'tune.gameEnded': 'the game step ended: {why}',
  'tune.gameBusy': '{name} kept the card busy for only {n} of {m} s.',
  'tune.failedBefore': 'failed before ({whyValues}: {why})',
  'tune.with': '{whyValues} (with {whyOthers})',
  'tune.minutes': 'Passed {n} minutes of tests',
  'tune.seconds': 'Passed {n} seconds of tests',
  'value.power': 'power limit {v}',
  'value.voltage': 'core voltage {v}',
  'value.coreMin': 'minimum core clock {v}',
  'value.coreOffset': 'core clock offset {v}',
  'value.coreMax': 'core clock limit {v}',
  'value.memOffset': 'memory clock offset {v}',
  'value.tdc': 'current limit (TDC) {v}',
  'value.tempTarget': 'target temperature {v}',
  'value.zeroOn': 'zero RPM on',
  'value.zeroOff': 'zero RPM off',
  'value.fanMin': 'minimum fan speed {v}',
  'value.fanTarget': 'target fan speed {v}',
  'value.acoustic': 'fan acoustic limit {v}',
  'value.none': 'no core clock limit',
  'gain.full': 'Full load: {why}',
  'gain.fullIn': 'full load: {why}',
  'gain.limit': 'At the power limit: {why}',
  'gain.limitIn': 'at the power limit: {why}',
  'gain.below': 'below it: {why}',
  'gain.game': 'A game at 60 fps: {why}',
  'gain.gameIn': 'a game at 60 fps: {why}',
  'gain.memory': 'memory {pct} %',
  'gain.faster': '{pct} % faster',
  'gain.slower': '{pct} % slower',
  'gain.less': '{watts} W less',
  'gain.more': '{watts} W more',
  'gain.none': '"{whyGoal}" gains nothing measurable on this card.',
  'gain.noneBut': '"{whyGoal}" gains nothing measurable on this card ({why}).',
  // The stability test's reasons (candela-gputest/src/journal.rs, gpu_test/control.rs).
  'test.lost': 'the device was lost: {why}',
  'test.hang': 'the card stopped answering: {why}',
  'test.fault': 'the driver logged a fault: {why}',
  'test.refused': 'the card was refused: {why}',
  'test.cantStart': 'the load couldn\'t start: {why}',
  'test.wrongSetup': 'wrong results while the load was set up: {why}',
  'test.hot': 'too hot: {why}',
  'test.hotGpu': 'the GPU reached {temp} °C (the test stops at {limit} °C)',
  'test.hotSpot': 'the hot spot reached {temp} °C (the test stops at {limit} °C)',
  'test.hotMemory': 'the memory reached {temp} °C (the test stops at {limit} °C)',
  'test.wrong': '{count} wrong results',
  'test.wrongMemory': '{count} memory words changed',
  'test.wrongPicture': '{count} wrong words in a picture',
  'test.passedThen': '{n} of {m} steps passed, then: {why}',
  'test.passed': '{n} of {m} steps passed',
  'test.untied': 'During {whyStep} the logs also named: {why}. It isn\'t tied to this card, so it doesn\'t count against it.',
  'test.otherWork': '{whyWork}: not on this card ({error}); those steps run the compute load',
  // A pin of the power plug ended a run, or kept one from starting (gpu_test/pins.rs).
  'pins.over5': 'pin {pin} of the power plug carried up to {amps} A for {n} s (it is rated for {rated} A)',
  'pins.over': 'pin {pin} of the power plug carried {amps} A (it is rated for {rated} A)',
  'pins.now': 'pin {pin} of the power plug carries {amps} A (it is rated for {rated} A)',
  'pins.none': 'pin {pin} of the power plug carried no current while the others carried {amps} A',
  'pins.notStarted': 'Not started: {why}',
  // Why a benchmark has no result, or what is missing from it (gpu_bench/).
  'bench.wrong': 'the card computed a wrong result: {why}',
  'bench.reset': 'the driver reset the card: {why}',
  'bench.driver': 'the graphics driver failed: {why}',
  'bench.cantStart': 'the benchmark couldn\'t start: {why}',
  'bench.ended': 'the benchmark ended by itself: {error}',
  'bench.memory': 'the benchmark needs {n} MB of free video memory at once; close other programs that use the card',
  'bench.noRays': 'without ray tracing: {why}',
  'bench.noFrames': 'without a frame rate: {why}',
  'bench.otherListed': 'another card ({card}) is listed in its place',
  'bench.otherCard': '{name} runs on another graphics card ({card})',
  'bench.notOpened': '{name} didn\'t start: {error}',
  'bench.noTest': '{name} didn\'t start its test',
  'bench.notStarted': '{name} didn\'t start',
  // Crash records: what the logs said, and what the card was doing.
  'crash.atGame': 'Crashed at {where} while {game} ran: {why}',
  'crash.atPower': 'Crashed at {where} W: {why}',
  'crash.atTemp': 'Crashed at {where} °C: {why}',
  'crash.atClock': 'Crashed at {where} MHz: {why}',
  'crash.game': 'Crashed while {game} ran: {why}',
  'crash.bare': 'Crashed: {why}',
  'recovered.atGame': 'Recovered at {where} while {game} ran: {why}',
  'recovered.atPower': 'Recovered at {where} W: {why}',
  'recovered.atTemp': 'Recovered at {where} °C: {why}',
  'recovered.atClock': 'Recovered at {where} MHz: {why}',
  'recovered.game': 'Recovered while {game} ran: {why}',
  'recovered.bare': 'Recovered: {why}',
  'event.xidAt': 'NVIDIA Xid {xid} on {pci}: {why}',
  'event.xid': 'NVIDIA Xid {xid}: {why}',
  'event.ring': 'AMD: a job on ring {ring} timed out',
  'event.hangProcess': 'Intel: GPU hang in {process} (process {id})',
  'event.hangIn': 'Intel: GPU hang in {process}',
  'event.drmReset': '{card}: a reset happened and the device recovered',
  'event.drmGone': '{card}: the device is unusable (recovery: {method})',
  'event.tdr': '{vendor}: the display driver stopped answering and was recovered (TDR)',
  'event.driver': '{provider}: driver event {id}',
  'event.whea': 'Hardware error (WHEA event {id})',
  'event.blue': 'The PC crashed with a blue screen (bug check {code})',
  'event.timeout': 'Windows recorded a GPU timeout (live kernel event {code})',
  'event.installed': '{vendor} driver installed',
  'event.added': '{card}: the graphics device was added (its driver loaded again)',
  // The values on the card, short, on the charts and in a benchmark's results (gpu_tune/search.rs, gpu_bench/readings.rs).
  'short.memory': 'memory {v} MHz',
  // Importing profiles (gpu/import.rs).
  'import.unread': 'This file can’t be read: {error}',
  'import.model': 'Its model text, {model}, names this card.',
  'import.otherModel': 'Its model text, {model}, names another card here ({other}): add it there instead.',
  'import.modelIs': 'Its model text is {model}.',
  'import.curve': 'Only the V/F curve is imported from GPU Tweak III, and this one can’t be: {error}.',
  // Any step by its name; last, as it says the least.
  'test.failed': '{whyStep} failed: {why}',
});

/** What was said before, by its English: the pages draw it again with every reading. @type {Map<string, string>} */
const known = new Map();

/** The parts of a list ("core clock offset +90 MHz, power limit 300 W") or of several sentences, each said, or '' when one isn't known. @param {string} text */
function parts(text) {
  // Values in a row ("+90 MHz · memory +500 MHz"): most say themselves.
  if (text.includes(' · ')) return text.split(' · ').map(say).join(' · ');
  for (const between of ['. ', '; ', ', ']) {
    const all = text.split(between);
    if (all.length < 2) continue;
    const texts = all.map((x, i) => (between === '. ' && i < all.length - 1 ? `${x}.` : x));
    const each = texts.map(say);
    if (each.every((x, i) => x !== texts[i])) return each.join(between === '. ' ? ' ' : between);
  }
  return '';
}

/** @param {string} text @returns {string} */
function say(text) {
  const fixed = served('service.gpu', text);
  if (fixed !== text) return fixed;
  const listed = parts(text) || said('performance.said', '', text, say);
  if (listed !== text || !text.endsWith('.')) return listed;
  const open = text.slice(0, -1);
  const phrase = say(open);
  return phrase === open ? text : `${phrase}.`;
}

/**
 * A text the service sends about a graphics card, in the language on show; '' for none.
 * Its big numbers ("1,950 MHz") are grouped as that language does it.
 * @param {string | null | undefined} text
 * @returns {string}
 */
export function gpuSaid(text) {
  if (!text || language() === 'en') return text ?? '';
  let is = known.get(text);
  if (is === undefined) {
    is = say(text);
    if (is !== text) is = is.replace(/\d{1,3}(?:,\d{3})+(?![\d,])/g, (n) => formatNumber(Number(n.replaceAll(',', ''))));
    if (known.size > 500) known.clear();
    known.set(text, is);
  }
  return is;
}

/** @param {unknown} v @returns {v is number} */
const num = (v) => typeof v === 'number' && Number.isFinite(v);

/** A clock in words: "1,905 MHz". @param {number} mhz */
export const mhzText = (mhz) => `${formatNumber(Math.round(mhz))} MHz`;
/** A voltage in words: "887.5 mV". @param {number} mv */
export const mvText = (mv) => `${formatNumber(Math.round(mv * 10) / 10)} mV`;
/** Seconds in words: "52 s", "4 min 46 s", "1 h 2 min". @param {number} s */
export function secondsText(s) {
  const n = Math.max(0, Math.round(s));
  if (n < 60) return `${num(s) && s > 0 && s < 1 ? formatNumber(Math.round(s * 10) / 10) : n} s`;
  if (n < 3600) return n % 60 ? `${Math.floor(n / 60)} min ${n % 60} s` : `${n / 60} min`;
  const m = Math.round(n / 60);
  return m % 60 ? `${Math.floor(m / 60)} h ${m % 60} min` : `${m / 60} h`;
}
