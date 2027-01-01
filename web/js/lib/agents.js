// @ts-check
// Coding agents (the service's Coding agents module, crates/candela-daemon/src/agents.rs):
// the lines that go into Claude Code's and Codex's own settings, so their hooks tell
// Candela what they do (`candela agent waiting`), and the events' words for Lighting.
//
// The hooks are the vendors' (read on 2026-12-24):
// Claude Code: https://code.claude.com/docs/en/hooks
// Codex: https://learn.chatgpt.com/docs/hooks

import { messages } from './i18n.js';

/** The module's id (`GET /api/modules`, `optional_modules`). */
export const AGENTS_MODULE = 'coding_agents';
/** What its events and signals start with: `agents.waiting`. */
export const AGENTS_SOURCE = 'agents';

/** The states, the one that wins first. */
export const AGENT_STATES = /** @type {const} */ (['waiting', 'working', 'done']);
/** @typedef {typeof AGENT_STATES[number]} AgentState */

/** The words it shows, in one place for translations. */
const t = messages('shell.agents', {
  waiting: 'Waiting for an answer',
  working: 'Working',
  done: 'Done',
});

/** A state in words. @param {AgentState} state */
export const stateWord = (state) => t(state);

/** The agents as a source of events for Lighting, in the form of a game (`GET /api/games`), by the module's name. */
export const agentsSource = () => ({
  id: AGENTS_SOURCE,
  name: 'Coding agents',
  events: AGENT_STATES.map((s) => ({ name: `${AGENTS_SOURCE}.${s}`, description: t(s), state: `${AGENTS_SOURCE}.${s}` })),
});

/**
 * One hook: when (the agent's event, and which of them), what it tells, and whether
 * the agent may go on meanwhile (`wait`: its last moments, when it wouldn't be sent).
 * @typedef {{ event: string, matcher?: string, state: AgentState | 'off', wait?: boolean }} Hook
 */

/**
 * The agents Candela has lines for.
 *
 * Claude Code asks in three ways: for a permission, with a question of its own, and
 * with a notification (an MCP server's form, a network request of its sandbox).
 * Nothing tells that a permission was given: the next step that ends does.
 * @type {readonly { id: 'claude' | 'codex', label: string, name: string, file: string, docs: string, exec: boolean, hooks: readonly Hook[], changed?: string }[]}
 */
export const AGENTS = Object.freeze([
  {
    id: 'claude', label: 'Claude Code', name: 'Claude', file: '~/.claude/settings.json', docs: 'https://code.claude.com/docs/en/hooks', exec: true,
    hooks: [
      { event: 'UserPromptSubmit', state: 'working' },
      { event: 'PostToolBatch', state: 'working' },
      { event: 'PermissionRequest', state: 'waiting' },
      { event: 'PreToolUse', matcher: 'AskUserQuestion', state: 'waiting' },
      { event: 'Notification', matcher: 'permission_prompt|elicitation_dialog|elicitation_url_dialog|agent_needs_input', state: 'waiting' },
      { event: 'Stop', state: 'done' },
      { event: 'StopFailure', state: 'done' },
      // A sub-agent's end: its own state ends (its input has its `agent_id`).
      { event: 'SubagentStop', state: 'off' },
      { event: 'Interrupt', state: 'off', wait: true },
      { event: 'SessionEnd', state: 'off', wait: true },
    ],
    // The day the lines last changed: lines pasted before then are to be pasted again.
    changed: '2026-12-31',
  },
  {
    id: 'codex', label: 'Codex', name: 'Codex', file: '~/.codex/hooks.json', docs: 'https://learn.chatgpt.com/docs/hooks', exec: false,
    hooks: [
      { event: 'UserPromptSubmit', state: 'working' },
      { event: 'PostToolUse', state: 'working' },
      { event: 'PermissionRequest', state: 'waiting' },
      { event: 'Stop', state: 'done' },
      { event: 'Interrupt', state: 'off', wait: true },
      { event: 'SessionEnd', state: 'off', wait: true },
    ],
  },
]);

/** @param {string | undefined} id */
export const agentOf = (id) => AGENTS.find((a) => a.id === id) ?? AGENTS[0];

/** The agent's file as this PC writes it. @param {string} file @param {boolean} windows */
export const fileOn = (file, windows) => (windows ? file.replace(/^~/, '%USERPROFILE%').replaceAll('/', '\\') : file);

/**
 * `program` for a command line: in quotes where the shell would take it apart (cmd on
 * Windows, else sh).
 * @param {string} program @param {boolean} windows
 */
export function quoted(program, windows) {
  if (/^[\w./:\\+-]+$/.test(program) && (windows || !program.includes('\\'))) return program;
  return windows ? `"${program}"` : `'${program.replaceAll("'", "'\\''")}'`;
}

/**
 * What goes into agent `id`'s file: JSON with a line for each hook. `command` is the
 * program its hooks run (`GET /api/agents`).
 * @param {string} id @param {{ program: string, windows: boolean }} command
 */
export function hookLines(id, { program, windows }) {
  const agent = agentOf(id);
  const lines = agent.hooks.map((k) => {
    const args = ['agent', k.state, '--name', agent.name];
    const run = agent.exec
      ? { type: 'command', command: program, args }
      : { type: 'command', command: [quoted(program, windows), ...args].join(' ') };
    const entry = { ...(k.matcher ? { matcher: k.matcher } : {}), hooks: [{ ...run, ...(k.wait ? {} : { async: true }) }] };
    return `    ${JSON.stringify(k.event)}: [${JSON.stringify(entry)}]`;
  });
  return `{\n  "hooks": {\n${lines.join(',\n')}\n  }\n}\n`;
}
