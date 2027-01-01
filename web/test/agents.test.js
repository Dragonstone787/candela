// The lines for the coding agents' own settings (js/lib/agents.js), and their events
// as Lighting lists them.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { AGENT_STATES, AGENTS, agentOf, agentsSource, fileOn, hookLines, quoted } from '../js/lib/agents.js';
import { lookFor } from '../js/lib/game-library.js';

const LINUX = { program: '/home/me/.local/bin/candela', windows: false };
const WINDOWS = { program: 'C:\\Program Files\\Candela\\candelaw.exe', windows: true };

test('Claude Code’s lines start the program itself, with its arguments', () => {
  const { hooks } = JSON.parse(hookLines('claude', WINDOWS));
  assert.deepEqual(hooks.UserPromptSubmit, [{ hooks: [{ type: 'command', command: WINDOWS.program, args: ['agent', 'working', '--name', 'Claude'], async: true }] }]);
  // Its own question, as a tool; never a matcher that names ExitPlanMode.
  assert.equal(hooks.PreToolUse[0].matcher, 'AskUserQuestion');
  assert.deepEqual(hooks.PreToolUse[0].hooks[0].args, ['agent', 'waiting', '--name', 'Claude']);
  assert.ok(!hookLines('claude', WINDOWS).includes('ExitPlanMode'));
  // The last ones are waited for: the session ends with them.
  for (const event of ['Interrupt', 'SessionEnd']) assert.equal('async' in hooks[event][0].hooks[0], false, event);
  // A sub-agent's end ends its own state.
  assert.deepEqual(hooks.SubagentStop, [{ hooks: [{ type: 'command', command: WINDOWS.program, args: ['agent', 'off', '--name', 'Claude'], async: true }] }]);
});

test('Codex’s lines are command lines, quoted for the shell that runs them', () => {
  const command = (/** @type {any} */ c) => JSON.parse(hookLines('codex', c)).hooks.PermissionRequest[0].hooks[0].command;
  assert.equal(command(LINUX), '/home/me/.local/bin/candela agent waiting --name Codex');
  assert.equal(command(WINDOWS), '"C:\\Program Files\\Candela\\candelaw.exe" agent waiting --name Codex');
  assert.equal(quoted('/opt/my apps/it\'s/candela', false), "'/opt/my apps/it'\\''s/candela'");
  assert.equal(quoted('C:\\Candela\\candelaw.exe', true), 'C:\\Candela\\candelaw.exe');
});

test('each agent says every state, once per moment, a line for each', () => {
  for (const a of AGENTS) {
    const text = hookLines(a.id, LINUX);
    const { hooks } = JSON.parse(text);
    assert.deepEqual(Object.keys(hooks), a.hooks.map((h) => h.event));
    assert.deepEqual([...new Set(a.hooks.map((h) => h.state))].sort(), ['done', 'off', 'waiting', 'working']);
    assert.equal(text.trimEnd().split('\n').length, a.hooks.length + 4);
  }
  assert.equal(agentOf('nobody').id, 'claude');
  assert.equal(fileOn('~/.codex/hooks.json', true), '%USERPROFILE%\\.codex\\hooks.json');
  assert.equal(fileOn('~/.codex/hooks.json', false), '~/.codex/hooks.json');
});

test('Lighting knows their events, and turns one on with the light the module adds', () => {
  const s = agentsSource();
  assert.deepEqual(s.events.map((e) => [e.name, e.state]), AGENT_STATES.map((k) => [`agents.${k}`, `agents.${k}`]));
  // As the service makes them (agents.rs, `Kind::light`).
  const light = (/** @type {number} */ i) => lookFor(s.id, s.events[i], 'recommended');
  assert.deepEqual([0, 1, 2].map((i) => light(i)?.effect.color), ['#ffb000', '#005aff', '#00ff50']);
  for (const i of [0, 1, 2]) assert.deepEqual([light(i)?.effect.type, light(i)?.effect.duration_ms, light(i)?.effect.fade_ms, light(i)?.hold], ['solid', 1000, 150, true]);
});
