// The plugin's actions, as the Stream Deck SDK sees them. Each one hands its
// events to the hub, which does the work for all of them.

import { SingletonAction } from '@elgato/streamdeck';
import { KINDS } from './logic.js';

/** One of Candela's actions (its id in manifest.json says which). */
export class CandelaAction extends SingletonAction {
  /**
   * @param {string} manifestId
   * @param {import('./hub.js').Hub} hub
   * @param {(ev: any) => Promise<void>} answer  Answers the property inspector.
   */
  constructor(manifestId, hub, answer) {
    super();
    this.manifestId = manifestId;
    this.kind = KINDS[manifestId];
    this.hub = hub;
    this.answer = answer;
  }

  onWillAppear(ev) {
    this.hub.appear(ev.action.id, this.kind, ev.action, ev.payload.settings, ev.payload.controller === 'Encoder');
  }

  onWillDisappear(ev) {
    this.hub.disappear(ev.action.id);
  }

  onDidReceiveSettings(ev) {
    this.hub.settings(ev.action.id, ev.payload.settings);
  }

  async onKeyDown(ev) {
    this.hub.settings(ev.action.id, ev.payload.settings);
    await this.hub.press(ev.action.id);
  }

  async onDialRotate(ev) {
    await this.hub.rotate(ev.action.id, ev.payload.ticks);
  }

  async onDialDown(ev) {
    await this.hub.dialPress(ev.action.id);
  }

  async onTouchTap(ev) {
    await this.hub.dialPress(ev.action.id);
  }

  async onSendToPlugin(ev) {
    await this.answer(ev);
  }
}

/** The actions, by their ids in manifest.json. */
export const ACTION_IDS = Object.keys(KINDS);
