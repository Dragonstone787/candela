// Pictures of the user guide (docs/images/guide/) for the pages on lighting,
// cooling, the graphics card and the monitor. docs-pictures.mjs makes them, after
// its own; see there for what a picture is.

/** The demo's lighting as it is at first: what the tutorial's pictures set up goes, and so does its game. */
const RAINBOW = {
  layers: [{ name: 'Rainbow', enabled: true, effect: { type: 'rainbow_wave' }, blend: 'normal', opacity: 1, devices: null, zones: null }],
  reactions: [],
  devices: {},
};

export const pictures = [
  {
    // lighting.md, "Put the devices where they really are": one row of fans selected.
    name: 'guide/lighting-arrange', width: 1500, height: 860,
    go: async ({ page, api, open }) => {
      await api('DELETE', '/api/adapters/lantern_rally');
      await api('PUT', '/api/scene', RAINBOW);
      await open('lighting/layout');
      await page.locator('select[aria-label="Backdrop"]').selectOption('case');
      await page.getByRole('button', { name: 'Port 1, UNI HUB SL-INF', exact: true }).first().click();
      await page.waitForTimeout(500);
    },
  },
  {
    // effects-and-reactions.md, "React to a game".
    name: 'guide/reactions', width: 1300, height: 800,
    go: async ({ page, api, open }) => {
      await api('PUT', '/api/modules/war_thunder', { installed: true });
      await open('games/wt');
      await page.click('.grx-pack[data-pack="recommended"]');
      await page.waitForTimeout(800);
      await open('lighting');
      await page.getByRole('button', { name: /War Thunder/ }).first().click();
      await page.waitForTimeout(500);
    },
  },
  {
    // cooling.md, at the top: a cooler's fans on a curve of their own, by the coolant.
    name: 'guide/cooling-curve', width: 1300, height: 1000,
    go: async ({ page, api, open }) => {
      await api('PUT', '/api/fans/virtual:aio/fans', {
        mode: 'curve', sensor: 'aio.coolant_temp', points: [[26, 30], [30, 40], [35, 65], [40, 100]],
      });
      await open('cooling');
      await page.locator('select[aria-label="Fans mode"]').first().waitFor();
      await page.getByText('Fans', { exact: true }).first().click();
      await page.mouse.move(0, 0);
      await page.waitForTimeout(1500);
    },
  },
  {
    // graphics-card.md, at the top.
    name: 'guide/performance-tune', width: 1300, height: 900,
    go: async ({ api, open }) => {
      await api('PUT', '/api/modules/gpu_stability', { installed: true });
      await open('performance/demo%3Agpu0/tuning');
    },
  },
  {
    // graphics-card.md, "See what a change brings". The demo has results from the start.
    name: 'guide/performance-bench', width: 1440, height: 640, clip: '.gpu-work',
    go: async ({ api, page, open }) => {
      await api('PUT', '/api/modules/gpu_stability', { installed: true });
      await open('performance/demo%3Agpu0/bench');
      await page.locator('cd-gpu-bench cd-table').waitFor();
    },
  },
  {
    // alerts.md.
    name: 'guide/monitor-alerts', width: 1300, height: 800, clip: 'dialog[open]',
    go: async ({ open }) => {
      await open('monitor/alerts');
    },
  },
];
