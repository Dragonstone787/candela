// The controls tests' entry, in place of js/main.js: the sliders of the website
// (<cd-slider>, ui.js's fader, the speed of an effect, the colour picker's hue) and a
// binding's curve in a page taller than the window, each telling the test what it was
// given (the speed and the hue: where its slider stands, 0 to 1).
import { fader } from '../../js/ui.js';
import { speedControl } from '../../js/editors/param-controls.js';
import { bindingCurve } from '../../js/editors/binding-curve.js';
import '../../js/kit/slider.js';
import '../../js/kit/colour.js';

/** What each control told, in order: [its name, the event, the value]. @type {[string, string, number][]} */
const told = [];
/** @type {any} */ (window).t = { told };

const slider = Object.assign(document.createElement('cd-slider'), { label: 'Brightness', percent: true, value: 0.5 });
slider.addEventListener('input', () => told.push(['slider', 'input', /** @type {any} */ (slider).value]));
slider.addEventListener('change', () => told.push(['slider', 'change', /** @type {any} */ (slider).value]));
const f = fader({ value: 0.5, percent: true, label: 'Opacity', onInput: (v) => told.push(['fader', 'input', v]), onCommit: (v) => told.push(['fader', 'change', v]) });
const speed = speedControl({ p: { key: 'speed', min: 0, max: 10 }, value: 5, onInput: () => told.push(['speed', 'input', Number(speed.querySelector('input')?.value)]) });
const picker = Object.assign(document.createElement('cd-colour-picker'), { value: '#33ff99' });
const hue = () => Number(/** @type {HTMLInputElement} */ (picker.querySelector('.kit-colour-range')).value) / 359;
for (const type of ['input', 'change']) picker.addEventListener(type, () => told.push(['hue', type, hue()]));
const curve = bindingCurve({ points: [[0, 0], [50, 0.5], [100, 1]], x: [0, 100], unit: '°C', onChange: (pts) => told.push(['curve', 'change', pts]) });

const box = (/** @type {Node} */ el) => Object.assign(document.createElement('div'), { style: 'width: 340px; margin: 24px 16px' }).appendChild(el).parentNode;
document.body.replaceChildren(box(slider), box(f.el), box(speed), box(curve.el), box(picker), Object.assign(document.createElement('div'), { style: 'height: 3000px' }));
document.body.append(Object.assign(document.createElement('p'), { id: 'ready' }));
