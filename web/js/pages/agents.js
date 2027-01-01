// @ts-check
// Coding agents in their module's side sheet (pages/modules.js): the light of each
// state in the active profile, the devices they show on, the agents that run now, and
// the lines for Claude Code's and Codex's settings (lib/agents.js). It reads
// `GET /api/agents` every few seconds and changes the lights with
// `PUT /api/agents/lights`; the agents' own files are the user's to change.

import { CdElement } from '../base/element.js';
import { html, live, nothing, repeat } from '../base/lit.js';
import { api, loadDevices, reportError, store } from '../core.js';
import { deviceLedCount } from '../data.js';
import { poll } from '../ui.js';
import { AGENT_STATES, AGENTS, AGENTS_SOURCE, agentOf, fileOn, hookLines, stateWord } from '../lib/agents.js';
import { formatDate, formatNumber, messages } from '../lib/i18n.js';
import { copyButton, outsideLink } from './settings/parts.js';
import '../kit/button.js';
import '../kit/colour.js';
import '../kit/help.js';
import '../kit/segmented.js';
import '../kit/switch.js';

/** The words it shows, in one place for translations. */
const t = messages('modules.agents', {
  lights: 'Lights',
  inProfile: 'in profile {name}',
  lightsAbout: 'About the lights',
  lightsOrder: 'With several agents, one that waits shows before one that works, and that one before one that is done.',
  lightsEnd: 'An agent that stops without saying so is forgotten: after an hour of waiting, half an hour of work, 5 minutes of done.',
  lightsMore: 'They are reactions of the profile: Lighting has other animations for them.',
  colourOf: 'Colour: {state}',
  show: 'Show: {state}',
  devices: 'Devices',
  all: 'All',
  now: 'Running now',
  none: 'None',
  setUp: 'Set-up',
  setUpAbout: 'About the set-up',
  setUpPaste: 'Paste the lines into the file; if it has “hooks” already, add them to those. The agent then runs a small command of Candela’s at these moments. It prints nothing and never holds the agent up.',
  setUpApproved: 'No agent tells when you have approved something: the light stays on “{waiting}” until that step ends.',
  setUpElsewhere: 'For an agent in WSL or on another computer, see “Modules” in Candela’s user guide.',
  agent: 'Agent',
  lines: 'Lines for {file}',
  copied: 'Copied',
  docs: '{agent}: hooks',
  trust: 'Then allow them once in Codex: /hooks',
  pasteAgain: 'These lines changed on {date}: a sub-agent that waits now shows by itself. Paste them again; older lines keep working.',
  onlyHere: 'Only on the PC Candela runs on',
  loadFailed: 'Couldn’t read the agents: {error}',
  saveFailed: 'Couldn’t change the lights',
});

/** @typedef {import('../lib/agents.js').AgentState} AgentState */

class AgentsPanel extends CdElement {
  static properties = {
    data: { state: true },
    error: { state: true },
    devices: { state: true },
    agent: { state: true },
  };

  constructor() {
    super();
    /** `GET /api/agents`; null until read. @type {any} */
    this.data = null;
    this.error = '';
    /** @type {{ id: string, name: string }[]} */
    this.devices = [];
    /** Whose lines show. @type {string} */
    this.agent = AGENTS[0].id;
    /** Changes on their way: what is read meanwhile may be older. */
    this.saving = 0;
    /** Counts the changes: an answer asked for before the newest one may be older too. */
    this.changes = 0;
  }

  connectedCallback() {
    super.connectedCallback();
    poll(() => this.#read(), 3000, this.life);
    loadDevices().then((/** @type {any[]} */ list) => {
      this.devices = list.filter((d) => deviceLedCount(d)).map((d) => ({ id: d.id, name: d.name }));
    }, () => {});
  }

  async #read() {
    if (this.saving) return;
    const at = this.changes;
    try {
      const data = await api.get('/api/agents');
      if (at === this.changes) this.data = data;
      this.error = '';
    } catch (e) { this.error = e instanceof Error ? e.message : String(e); }
  }

  /** Changes the lights: shown at once, put back when the service refuses. @param {Record<string, any>} patch */
  async #save(patch) {
    const before = this.data;
    const lights = { ...before.lights };
    for (const [k, v] of Object.entries(patch)) lights[k] = v && !Array.isArray(v) ? { ...lights[k], ...v } : v;
    this.data = { ...before, lights };
    this.saving++;
    this.changes++;
    try {
      const saved = await api.put('/api/agents/lights', patch);
      this.data = { ...this.data, lights: saved };
    } catch (e) {
      this.data = before;
      reportError(e, t('saveFailed'));
    } finally { this.saving--; }
  }

  /** Plays a state's light for a moment. @param {AgentState} state */
  async #show(state) {
    try { await api.post('/api/events', { name: `${AGENTS_SOURCE}.${state}` }); } catch (e) { reportError(e); }
  }

  /** @param {AgentState} state */
  #light(state) {
    const l = this.data.lights[state];
    const word = stateWord(state);
    return html`<li class="ag-light" data-state=${state}>
      <cd-switch label=${word} ?checked=${live(!!l.enabled)} @change=${(/** @type {Event} */ e) => this.#save({ [state]: { enabled: /** @type {any} */ (e.target).checked } })}></cd-switch>
      <cd-button small ghost icon-only icon="play" label=${t('show', { state: word })} ?disabled=${!l.enabled} @click=${() => this.#show(state)}></cd-button>
      <cd-colour compact hide-label label=${t('colourOf', { state: word })} placement="bottom-end" .value=${l.color}
        @change=${(/** @type {Event} */ e) => this.#save({ [state]: { color: /** @type {any} */ (e.target).value } })}></cd-colour>
    </li>`;
  }

  /** The devices the lights show on: all of them, or the chosen ones. */
  #deviceChips() {
    const chosen = /** @type {string[] | null} */ (this.data.lights.devices);
    const known = new Set(this.devices.map((d) => d.id));
    // One that isn't connected now stays, by its id.
    const list = [...this.devices, ...(chosen ?? []).filter((id) => !known.has(id)).map((id) => ({ id, name: id }))];
    /** @param {string} id @param {boolean} on */
    const pick = (id, on) => {
      const ids = on ? [...new Set([...(chosen ?? []), id])] : (chosen ?? []).filter((x) => x !== id);
      this.#save({ devices: ids.length ? ids : null });
    };
    return html`<div class="chips" role="group" aria-label=${t('devices')}>
      <label class="chip"><input type="checkbox" .checked=${live(!chosen)} @change=${(/** @type {Event} */ e) => {
        // All is left by choosing a device, not by taking All away.
        if (/** @type {HTMLInputElement} */ (e.target).checked) this.#save({ devices: null }); else this.requestUpdate();
      }}><span>${t('all')}</span></label>
      ${repeat(list, (d) => d.id, (d) => html`<label class="chip"><input type="checkbox" .checked=${live(!!chosen?.includes(d.id))}
        @change=${(/** @type {Event} */ e) => pick(d.id, /** @type {HTMLInputElement} */ (e.target).checked)}><span>${d.name}</span></label>`)}
    </div>`;
  }

  /** @param {{ name: string, state: AgentState, for_s: number }} a */
  #running(a) {
    const minutes = Math.floor(a.for_s / 60);
    return html`<li class="mb-item is-single"><span class="mb-item-name">${a.name}</span>
      <span class="mb-item-act mbs-n">${[stateWord(a.state), minutes ? formatNumber(minutes, { style: 'unit', unit: 'minute', unitDisplay: 'short' }) : ''].filter(Boolean).join(' · ')}</span></li>`;
  }

  #setUp() {
    const agent = agentOf(this.agent);
    const command = this.data.command;
    const file = fileOn(agent.file, !!command?.windows);
    const lines = command ? hookLines(agent.id, command) : '';
    return html`<section class="mbs-part" data-part="setup" aria-label=${t('setUp')}>
      <div class="mbs-head"><h3>${t('setUp')}</h3><cd-help label=${t('setUpAbout')} .text=${[t('setUpPaste'), t('setUpApproved', { waiting: stateWord('waiting') }), t('setUpElsewhere')]}></cd-help></div>
      <div class="ag-row"><cd-segmented small label=${t('agent')} hide-label .options=${AGENTS.map((a) => ({ value: a.id, label: a.label }))} .value=${agent.id}
        @change=${(/** @type {Event} */ e) => { this.agent = /** @type {any} */ (e.target).value; }}></cd-segmented><span class="mbs-grow"></span>
        ${outsideLink(agent.docs, t('docs', { agent: agent.label }))}</div>
      ${command ? html`<div class="ag-row"><code class="ag-file" title=${file}>${file}</code><span class="mbs-grow"></span>${copyButton(lines, t('copied'))}</div>
        <pre class="ag-lines" tabindex="0" aria-label=${t('lines', { file })}>${lines}</pre>
        ${agent.id === 'codex' ? html`<p class="mbs-none">${t('trust')}</p>` : nothing}
        ${agent.changed ? html`<cd-note tone="info" data-role="ag-paste-again" text=${t('pasteAgain', { date: formatDate(new Date(`${agent.changed}T12:00:00`), { dateStyle: 'long' }) })}></cd-note>` : nothing}`
      : html`<p class="mbs-none">${t('onlyHere')}</p>`}
    </section>`;
  }

  render() {
    if (!this.data) return this.error ? html`<p class="mbs-none" role="status">${t('loadFailed', { error: this.error })}</p>` : nothing;
    const { lights, agents } = this.data;
    return html`<section class="mbs-part" data-part="lights" aria-label=${t('lights')}>
        <div class="mbs-head"><h3>${t('lights')}</h3><cd-help label=${t('lightsAbout')} .text=${[t('lightsOrder'), t('lightsEnd'), t('lightsMore')]}></cd-help>
          <span class="mbs-grow"></span><span class="mbs-n">${t('inProfile', { name: lights.profile ?? store.profile.active })}</span></div>
        <ul class="ag-lights">${AGENT_STATES.map((s) => this.#light(s))}</ul>
        ${this.#deviceChips()}
      </section>
      <section class="mbs-part" data-part="running" aria-label=${t('now')}>
        <div class="mbs-head"><h3>${t('now')}</h3>${agents.length ? nothing : html`<span class="mbs-n">${t('none')}</span>`}</div>
        ${agents.length ? html`<ul class="mb-items">${agents.map((/** @type {any} */ a) => this.#running(a))}</ul>` : nothing}
      </section>
      ${this.#setUp()}`;
  }
}
customElements.define('cd-agents', AgentsPanel);
