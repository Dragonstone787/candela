// @ts-check
// What a game or data source says when it has no data (`diagnostics.last_error`
// of `GET /api/adapters`), in the language on show. The rarer ones, and what a
// server or Windows said, stay as they came.

import { messages, said } from './i18n.js';

messages('games.diagnostics', {
  waiting: 'waiting for {process} to run',
  waitingUdp: 'waiting for {process} to run, then listening on {address}',
  udpTaken: 'another program listens on {address}: only one of the two gets the game\'s data, and it has to pass it on to the other (retrying)',
  ignoring: 'ignoring pushed data: {process} is not running',
  noPush: 'no data within {n} s: is the game set up to send to {path}?',
  noUdp: 'no datagrams on {address} within {n} s',
  noLines: 'no new lines in {file} within {n} s',
  noScript: 'the script runs but has sent no data within {n} s',
  exited: 'the script exited ({status}) after {n} s; restarting in {again} s',
  refusedTcp: '{address}: connection refused (the game is not running, or its data output is off)',
  refused: '{address}: connection refused (the game is not running)',
  noMemory: 'the game has no shared memory called {name} (yet)',
  otherMemory: 'the shared memory {name} was ignored: it doesn\'t have the `magic` bytes',
  pipboyOff: '{address}: connection refused (the game is not running, or Pip-Boy App Enabled is off in its settings)',
  pipboyBusy: 'the game already talks to another Pip-Boy app: close that one',
  wtDown: 'War Thunder is not running (nothing answers at {address})',
  wtOther: 'War Thunder is not running: something answers at {address}, but not like the game\'s telemetry ({reason}). Another program may use the port.',
});

/** @param {string} text */
export const diagnosticText = (text) => said('games.diagnostics', '', text);
