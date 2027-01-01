// The editor of a data source of the user's own (pages/adapter-editor.js) in a
// browser: a number it keeps inside its limits shows as kept.
import { after, before, describe, test } from 'node:test';
import assert from 'node:assert/strict';
import { skipReason, start, until } from './harness.js';

const skip = await skipReason();

describe('the data source editor', { skip }, () => {
  /** @type {Awaited<ReturnType<typeof start>>} */
  let h;
  /** @type {import('playwright-core').Page} */
  let page;
  before(async () => {
    h = await start();
    ({ page } = await h.page({ width: 1440, height: 900 }));
    await page.goto(`${h.url}/#/kit`);
    await page.waitForSelector('cd-section');
    await page.evaluate(() => import('/js/pages/adapters.js').then((m) => m.newDataSource()));
    await page.waitForSelector('[data-role="interval"]');
  });
  after(() => h?.close());

  test('"Every" shows the number the definition gets', async () => {
    const every = page.locator('[data-role="interval"]');
    await every.fill('5');
    await every.dispatchEvent('change');
    assert.equal(await every.inputValue(), '20');
    await until(page, () => /"interval_ms": 20\b/.test([...document.querySelectorAll('textarea')].pop()?.value || ''));
    await every.fill('100000');
    await every.dispatchEvent('change');
    assert.equal(await every.inputValue(), '60000');
  });

  test('the numbers of a datagram take a comma, and Up and Down step them', async () => {
    const text = page.locator('textarea').last();
    await text.fill(JSON.stringify({ id: 'x', name: 'X', type: 'udp_binary', bind: '127.0.0.1:5300', layout: [{ name: 'rpm', offset: 4, type: 'f32le' }] }, null, 2));
    const scale = page.locator('[data-role="scale"]');
    await scale.fill('0,25');
    await until(page, () => /"scale": 0\.25\b/.test([...document.querySelectorAll('textarea')].pop()?.value || ''));
    await page.locator('[data-role="offset"]').press('ArrowUp');
    await until(page, () => /"offset": 5\b/.test([...document.querySelectorAll('textarea')].pop()?.value || ''));
    await page.locator('[data-role="port"]').fill('6000');
    await page.locator('[data-role="port"]').press('Tab');
    await until(page, () => /6000/.test([...document.querySelectorAll('textarea')].pop()?.value || ''));
  });
});
