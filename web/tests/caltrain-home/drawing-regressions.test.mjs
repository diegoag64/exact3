import { expect, test } from 'bun:test';
import { join } from 'node:path';
import { suiteBrowser } from '../../../tools/browser/launch.mjs';
import { serve } from './support.mjs';

const publication = process.env.EXACT_CALTRAIN_SITE;
const selector = id => `[data-testid="map-${id}"] canvas`;
const frame = page => page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));

function observe() {
  globalThis.trains = {};
  globalThis.drawWork = { started: 0, ended: 0, sent: 0, visits: 0, cleared: 0 };
  const PlatformWorker = Worker;
  globalThis.Worker = class extends PlatformWorker {
    constructor(...args) {
      super(...args);
      drawWork.started++;
    }
    terminate() {
      drawWork.ended++;
      return super.terminate();
    }
    postMessage(message, transfer) {
      if (typeof message[0] === 'number') drawWork.sent++;
      return super.postMessage(message, transfer);
    }
  };
  const contains = Node.prototype.contains;
  Node.prototype.contains = function (node) {
    if (node?.tagName === 'CANVAS') drawWork.visits++;
    return contains.call(this, node);
  };
  const clear = CanvasRenderingContext2D.prototype.clearRect;
  CanvasRenderingContext2D.prototype.clearRect = function (...args) {
    if (this.canvas.parentElement.dataset.testid === 'map-0') drawWork.cleared++;
    return clear.apply(this, args);
  };
  const fill = CanvasRenderingContext2D.prototype.fillRect;
  CanvasRenderingContext2D.prototype.fillRect = function (...args) {
    if (this.fillStyle === '#2980e6') {
      const id = this.canvas.parentElement.dataset.testid;
      (trains[id] ??= []).push(args[1]);
    }
    return fill.apply(this, args);
  };
}

async function withPage(mode, size, check) {
  const site = serve(join(publication, `drawing-regression-${mode}-${size}`));
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    await page.addInitScript(observe);
    await check(page, site.url.href);
  } finally {
    await browser.close();
    site.stop(true);
  }
}

const position = (page, id, y) => page.waitForFunction(([id, y]) =>
  Math.abs(trains['map-' + id]?.at(-1) - y) < 1e-8, [id, y], {timeout: 2000});
const trainY = elapsed => 21 + 108 * (10_000 - elapsed) / 1_200_000;
const click = (page, id) => page.getByTestId(id).click();

for (const mode of ['release', 'development']) {
  test.skipIf(!publication)(`${mode} publishes the nested accepted drawing after the outer turn`, async () => {
    for (const seed of [false, true]) {
      await withPage(mode, 8, async (page, url) => {
        const edits = [['commitView();scan(true);', 'commitView();self.afterDrawCommit?.();scan(true);']];
        if (seed) edits.push([
          'const drawStart=drawBatch.length;drawDepth++;',
          'const drawStart=drawBatch.length;if(drawDepth)drawBatch.length=0;drawDepth++;',
        ]);
        await page.route(url, async route => {
          const response = await route.fetch();
          let body = await response.text();
          for (const [anchor, replacement] of edits) {
            const parts = body.split(anchor);
            expect(parts.length, anchor).toBe(2);
            body = parts.join(replacement);
          }
          await route.fulfill({response, body});
        });
        await page.goto(url);
        await position(page, 0, trainY(0));
        await page.evaluate(() => {
          self.afterDrawCommit = () => {
            delete self.afterDrawCommit;
            document.querySelector('[data-testid=move-extra]').click();
          };
        });
        await click(page, 'move');
        await position(page, 1, trainY(2000));
        await position(page, 0, trainY(seed ? 0 : 1000));
        expect(await page.evaluate(() => trains['map-0'].length)).toBe(seed ? 1 : 2);
      });
    }
  }, 10_000);

  test.skipIf(!publication)(`${mode} replays all mounted canvases after a held carrier load`, () =>
    withPage(mode, 8, async (page, url) => {
      const opened = Promise.withResolvers(), resume = Promise.withResolvers();
      await page.route('**/drawers/*.js', async route => {
        opened.resolve();
        await resume.promise;
        await route.continue();
      });
      try {
        await page.goto(url, {waitUntil: 'domcontentloaded'});
        await opened.promise;
        await click(page, 'move');
        await click(page, 'move');
        await click(page, 'refuse');
      } finally {
        resume.resolve();
      }
      await position(page, 0, trainY(2000));
      for (let i = 1; i < 8; i++) await position(page, i, trainY(0));
    }), 10_000);

  test.skipIf(!publication)(`${mode} repairs the DOM after a refused platform turn`, () =>
    withPage(mode, 'refusal', async (page, url) => {
      const errors = [];
      page.on('pageerror', error => errors.push(String(error)));
      await page.goto(url);
      await position(page, 0, trainY(0));
      await click(page, 'refuse');
      await frame(page);
      expect(errors).toEqual([]);
      expect(await page.evaluate(() => drawWork.sent)).toBe(1);
      await click(page, 'move');
      await position(page, 0, trainY(1000));
    }), 10_000);

  test.skipIf(!publication)(`${mode} invalidates a surface argument also read by a scalar leaf`, () =>
    withPage(mode, 8, async (page, url) => {
      await page.goto(url);
      await position(page, 0, trainY(0));
      await click(page, 'select');
      expect(await page.getByTestId('selected').innerText()).toBe('b');
      await position(page, 0, 129);
    }), 10_000);


  test.skipIf(!publication)(`${mode} replaces a worker blocked by a timed-out or retired canvas`, async () => {
    for (const retire of [false, true]) {
      await withPage(mode, 8, async (page, url) => {
        const diagnostics = [];
        let downloads = 0;
        page.on('console', message => {
          if (message.type() === 'error') diagnostics.push(message.text());
        });
        await page.route('**/drawers/*.wasm', route => {
          downloads++;
          return route.fulfill({
            path: join(publication, 'regression-spin.wasm'), contentType: 'application/wasm',
          });
        });
        await page.goto(url);
        for (let i = 0; i < 8; i++) await position(page, i, trainY(0));
        await click(page, 'move');
        await page.waitForFunction(() => drawWork.sent > 8);
        await click(page, 'move-extra');
        await click(page, 'move-extra');
        if (retire) {
          await click(page, 'hide');
          expect(await page.locator(selector(0)).count()).toBe(0);
          await page.waitForFunction(() => drawWork.ended === 1, null, {timeout: 800});
        }
        await page.waitForFunction(() => drawWork.ended === 1, null, {timeout: 4000});
        await position(page, 1, trainY(4000));
        expect(await page.evaluate(() => drawWork.started)).toBe(2);
        expect(await page.evaluate(() => trains['map-1'].length)).toBe(2);
        expect(downloads).toBe(1);
        expect(diagnostics.filter(message => message.includes('2000 ms'))).toHaveLength(retire ? 0 : 1);
      });
    }
  }, 15_000);

  test.skipIf(!publication)(`${mode} never replays an unwritten rectangle from a prior draw`, () =>
    withPage(mode, 1, async (page, url) => {
      await page.route('**/drawers/*.wasm', route => route.fulfill({
        path: join(publication, 'stale-output.wasm'), contentType: 'application/wasm',
      }));
      await page.goto(url);
      await position(page, 0, trainY(0));
      await click(page, 'move');
      await page.waitForFunction(() => drawWork.cleared > 1);
      await frame(page);
      const stale = await page.locator(selector(0)).evaluate(canvas => {
        return [...canvas.getContext('2d').getImageData(canvas.width / 2 - 20, 23, 1, 1).data];
      });
      expect(stale).toEqual([0, 0, 0, 0]);
    }), 10_000);

  test.skipIf(!publication)(`${mode} draws one changed canvas without visiting retained canvases`, async () => {
    for (const [size, seed] of [[1, false], [8, false], [64, false], [8, true]]) {
      await withPage(mode, size, async (page, url) => {
        if (seed) {
          await page.route('**/drawers/*.js', async route => {
            const response = await route.fetch();
            const parts = (await response.text()).split('for (const [canvas,args] of rows) {');
            expect(parts.length).toBe(2);
            await route.fulfill({response, body: parts.join(
              'for(const record of drawBoxes.values())drawAttached(record);for (const [canvas,args] of rows) {',
            )});
          });
        }
        await page.goto(url);
        for (let i = 0; i < size; i++) await position(page, i, trainY(0));
        const run = id => page.evaluate(id => {
          const before = {...drawWork}, start = performance.now();
          document.querySelector(`[data-testid=${id}]`).click();
          return {before, turnMs: performance.now() - start};
        }, id);
        const work = async reading => ({turnMs: reading.turnMs, ...await page.evaluate(before => ({
          visits: drawWork.visits - before.visits,
          sent: drawWork.sent - before.sent,
        }), reading.before)});
        const quiet = await run('quiet');
        await frame(page);
        const quietWork = await work(quiet);
        expect([quietWork.visits, quietWork.sent]).toEqual([0, 0]);
        const changed = await run('move');
        await position(page, 0, trainY(1000));
        const changedWork = await work(changed);
        expect(changedWork.visits <= 5).toBe(!seed);
        expect(changedWork.sent).toBe(1);
        console.log(JSON.stringify({mode, size, seed, quiet: quietWork, changed: changedWork}));
      });
    }
  }, 15_000);
}
