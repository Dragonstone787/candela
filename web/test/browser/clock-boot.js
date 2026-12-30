// The clock tests' entry, in place of js/main.js: the kit's clock, the live
// LEDs' drawing on it (core.js) and the stage that shows them, for the test to drive.
import { drawLeds, live, requestDraw } from '../../js/core.js';
import { Stage } from '../../js/editors/stage.js';
import { cancelFrame, frame, frameIn } from '../../js/kit/clock.js';

/** @type {any} */ (window).t = { frame, frameIn, cancelFrame, drawLeds, requestDraw, live, Stage };
document.body.append(Object.assign(document.createElement('p'), { id: 'ready' }));
