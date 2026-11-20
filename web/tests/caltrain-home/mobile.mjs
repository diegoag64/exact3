import { join } from 'node:path';
import { suiteBrowser } from '../../../tools/browser/launch.mjs';
import { serve } from './support.mjs';

const publication = process.env.EXACT_CALTRAIN_SITE;
if (!publication) throw Error('Set EXACT_CALTRAIN_SITE to a Home test publication');
const sites = ['release', 'development'].map(mode => [mode, serve(join(publication, mode), true)]);
const browser = await suiteBrowser();

async function read(site) {
  const page = await browser.newPage({
    viewport: {width: 390, height: 844}, isMobile: true, deviceScaleFactor: 1,
  });
  try {
    const cdp = await page.context().newCDPSession(page);
    await cdp.send('Network.enable');
    await cdp.send('Network.setCacheDisabled', {cacheDisabled: true});
    await cdp.send('Emulation.setCPUThrottlingRate', {rate: 4});
    await cdp.send('Network.emulateNetworkConditions', {
      offline: false, latency: 150, downloadThroughput: 200_000, uploadThroughput: 93_750,
      connectionType: 'cellular3g',
    });
    await page.addInitScript(() => {
      function firstBoard() {
        const board = document.querySelector('[data-testid="board-north"]');
        const rect = board?.getBoundingClientRect();
        if (rect?.width && rect.top < innerHeight && getComputedStyle(board).visibility === 'visible' &&
          board.querySelector('[data-testid^="countdown-mv-north"]')) {
          globalThis.firstBoardMs = performance.now();
        } else {
          requestAnimationFrame(firstBoard);
        }
      }
      requestAnimationFrame(firstBoard);
    });
    const response = await page.goto(site.url.href, {waitUntil: 'load'});
    if (response.headers()['content-encoding'] !== 'br') throw Error('Expected Brotli HTML');
    await page.waitForFunction(() => globalThis.firstBoardMs > 0);
    return await page.evaluate(() => globalThis.firstBoardMs);
  } finally {
    await page.context().close();
  }
}

try {
  const samples = Object.fromEntries(sites.map(([mode]) => [mode, []]));
  for (const [, site] of sites) await read(site);
  for (let i = 0; i < 11; i++) {
    for (const [mode, site] of i % 2 ? sites.toReversed() : sites) {
      samples[mode].push(await read(site));
    }
  }
  const summaries = Object.fromEntries(Object.entries(samples).map(([mode, values]) => {
    const sorted = values.toSorted((a, b) => a - b);
    return [mode, {min: sorted[0], p50: sorted[5], p75: sorted[8], max: sorted[10]}];
  }));
  console.log(JSON.stringify({browser: browser.browser.version(), summaries, samples}));
} finally {
  await browser.close();
  for (const [, site] of sites) site.stop(true);
}
