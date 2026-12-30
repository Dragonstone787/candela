import { test } from 'node:test';
import assert from 'node:assert/strict';
import { installDialog, jobBadge, jobProgress, jobSteps, startedText } from '../js/lib/installs.js';

const pawnio = {
  name: 'PawnIO',
  install: { method: 'direct', methods: ['direct', 'winget'], package: 'namazso.PawnIO', update: false, version: '2.2.0', source: 'GitHub', prompt: true },
};
const webview = {
  name: 'Microsoft Edge WebView2 Runtime',
  install: { method: 'direct', methods: ['direct'], package: 'Microsoft.EdgeWebView2Runtime', update: false, version: '1.3.327.23', source: 'Microsoft', prompt: false },
};

test('the dialog says what Candela downloads, checks and runs', () => {
  const d = installDialog(pawnio);
  assert.equal(d.title, 'Install PawnIO?');
  assert.equal(d.confirm, 'Install');
  assert.match(d.message, /maker’s own installer for PawnIO \(version 2\.2\.0\) from GitHub/);
  assert.match(d.message, /SHA-256/);
  assert.match(d.message, /Windows asks for permission/);
  assert.match(d.message, /If the download fails, Candela uses winget/);
  // With administrator rights: no prompt, no winget.
  const w = installDialog(webview);
  assert.doesNotMatch(w.message, /permission|winget/);
  const update = installDialog({ ...pawnio, install: { ...pawnio.install, update: true } });
  assert.deepEqual([update.title, update.confirm], ['Update PawnIO?', 'Update']);
});

test('winget alone keeps its own words', () => {
  const d = installDialog({ name: 'PawnIO', install: { method: 'winget', methods: ['winget'], package: 'namazso.PawnIO' } });
  assert.match(d.message, /runs winget.*package namazso\.PawnIO/);
  assert.match(startedText({ name: 'PawnIO', install: { method: 'winget' } }), /with winget/);
});

test('the steps follow the job', () => {
  const at = (step, how = pawnio.install) => jobSteps(how, { state: 'running', method: 'direct', step }).map((s) => `${s.key}:${s.state}`);
  assert.deepEqual(at('downloading'), ['downloading:now', 'checking:next', 'prompt:next', 'installing:next']);
  assert.deepEqual(at('prompt'), ['downloading:done', 'checking:done', 'prompt:now', 'installing:next']);
  assert.deepEqual(at('installing', webview.install), ['downloading:done', 'checking:done', 'installing:now']);
  // Starting (no step yet): all still to come.
  assert.deepEqual(at(null, webview.install), ['downloading:next', 'checking:next', 'installing:next']);
  // winget takes its own steps; a finished job has none.
  assert.deepEqual(jobSteps(pawnio.install, { state: 'running', method: 'winget', step: 'installing' }), []);
  assert.deepEqual(jobSteps(pawnio.install, { state: 'done', method: 'direct' }), []);
  assert.deepEqual(jobSteps(pawnio.install, null), []);
});

test('progress only while downloading, and the badge by step', () => {
  assert.equal(jobProgress({ state: 'running', step: 'downloading', progress: 0.45 }), 0.45);
  assert.equal(jobProgress({ state: 'running', step: 'downloading', progress: 3 }), 1);
  assert.equal(jobProgress({ state: 'running', step: 'checking', progress: 1 }), null);
  assert.equal(jobProgress({ state: 'done', step: null, progress: null }), null);
  assert.equal(jobBadge({ step: 'downloading' }), 'Downloading…');
  assert.equal(jobBadge({ step: 'prompt' }), 'Waiting for you');
  assert.equal(jobBadge(null), 'Installing…');
  assert.match(startedText(pawnio), /^Installing PawnIO: downloading its installer\. Windows asks for permission/);
  assert.equal(startedText(webview), 'Installing Microsoft Edge WebView2 Runtime: downloading its installer');
});
