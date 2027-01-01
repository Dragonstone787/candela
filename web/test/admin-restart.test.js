// "Run with administrator rights" restarts Candela: the page tells when it came back without them.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { ADMIN_RESTART_WAIT, adminRestart } from '../js/lib/admin-restart.js';

test('a restart that came back without administrator rights is noticed, once the new run answers', () => {
  const asked = { run: 'a', at: 1000 };
  assert.equal(adminRestart(asked, { instance: 'a', admin: false }, 2000), 'waiting');
  assert.equal(adminRestart(asked, null, 2000), 'waiting');
  assert.equal(adminRestart(asked, { instance: 'b', admin: false }, 3000), 'without');
  assert.equal(adminRestart(asked, { instance: 'b', admin: true }, 3000), 'with');
  // Too long ago, or nothing asked: whatever runs now isn't that restart.
  assert.equal(adminRestart(asked, { instance: 'b', admin: false }, 1000 + ADMIN_RESTART_WAIT + 1), 'none');
  assert.equal(adminRestart(null, { instance: 'b', admin: false }, 3000), 'none');
  assert.equal(adminRestart(/** @type {any} */ ({ run: 1, at: 0 }), { instance: 'b' }, 0), 'none');
});
