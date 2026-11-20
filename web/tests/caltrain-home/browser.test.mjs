import { expect, test } from 'bun:test';
import { join } from 'node:path';
import { suiteBrowser } from '../../../tools/browser/launch.mjs';
import { interceptPublication, serve, leaves } from './support.mjs';

const publication = process.env.EXACT_CALTRAIN_SITE;
const oracle = publication && await Bun.file(join(publication, 'runner.json')).json();
const boards = async page => Promise.all(['board-north', 'board-south'].map(id => leaves(page, id)));
const countdown = id => `[data-testid^="countdown-${id}"]`;

function installClock() {
  let now = 0, nextId = 0;
  const queue = new Map();
  globalThis.exactClock = {
    now: () => now,
    set: (callback, delay) => {
      const id = ++nextId;
      queue.set(id, {callback, at: now + delay});
      return id;
    },
    clear: id => queue.delete(id),
  };
  globalThis.advance = cutoff => {
    let fired = 0;
    while (queue.size) {
      const [id, next] = [...queue].sort(([, a], [, b]) => a.at - b.at)[0];
      if (next.at > cutoff) break;
      now = next.at;
      queue.delete(id);
      next.callback();
      if (++fired > 1000) throw Error('Too many timer callbacks');
    }
    now = cutoff;
    return fired;
  };
}

for (const mode of ['release', 'development']) {
  test.skipIf(!publication)(`${mode} boards and picker match the headless runner`, async () => {
    const site = serve(join(publication, mode));
    const browser = await suiteBrowser();
    try {
      const cold = await browser.newPage({javaScriptEnabled: false});
      await cold.goto(site.url.href);
      expect(await boards(cold)).toEqual(oracle.initial);
      expect(await cold.getByTestId('line-map').getByText('Mountain View', {exact: true}).count()).toBe(1);

      const page = await browser.newPage();
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      await page.addInitScript(installClock);
      await page.goto(site.url.href);
      expect(await boards(page)).toEqual(oracle.initial);
      expect(await page.evaluate(() => globalThis.advance(720_000))).toBe(720);
      expect(await boards(page)).toEqual(oracle.onTime);
      expect(await page.locator(countdown('mv-south')).first().textContent()).toBe('0');
      expect(await page.evaluate(() => globalThis.advance(721_000))).toBe(1);
      expect(await boards(page)).toEqual(oracle.after);
      expect(await page.locator(countdown('mv-south')).first().textContent()).not.toBe('0');
      await page.getByTestId('change-station').click();
      await page.getByTestId('station-paloalto').first().click();
      expect(await page.getByTestId('station-name').textContent()).toBe('Palo Alto');
      expect(await boards(page)).toEqual(oracle.selected);
      await page.getByTestId('change-station').click();
      await page.getByTestId('station-search').fill('sAn');
      expect(await page.getByTestId('station-search').inputValue()).toBe('sAn');
      expect((await leaves(page, 'stations-screen')).filter(text => !text.startsWith('searching ·'))).toEqual(oracle.search);
      expect(errors).toEqual([]);
    } finally {
      await browser.close();
      site.stop(true);
    }
  }, 30_000);

  test.skipIf(!publication)(`${mode} catches up after a suspended timer`, async () => {
    const site = serve(join(publication, mode));
    const browser = await suiteBrowser();
    try {
      async function journey(seeded) {
        const page = await browser.newPage();
        try {
          const errors = [];
          page.on('pageerror', error => errors.push(error.message));
          await page.addInitScript(() => {
            const initial = performance.now();
            let now = initial, timer;
            globalThis.exactClock = {
              now: () => now,
              set: next => { timer = next; return 1; },
              clear: () => { timer = undefined; },
            };
            globalThis.resume = elapsed => {
              if (!timer) throw Error('No timer was armed');
              now = initial + elapsed;
              timer();
            };
          });
          if (seeded) {
            await interceptPublication(page, site.url.href, 'const $clockAt=c.now()-$clockOrigin;',
              'const $clockAt=(globalThis.callbacks=(globalThis.callbacks??0)+1)*1000;');
          }
          await page.goto(site.url.href);
          expect(await boards(page)).toEqual(oracle.initial);
          await page.evaluate(() => globalThis.resume(720_000));
          const onTime = await boards(page);
          await page.evaluate(() => globalThis.resume(721_000));
          const after = await boards(page);
          expect(errors).toEqual([]);
          return {onTime, after};
        } finally {
          await page.context().close();
        }
      }
      expect(await journey(false)).toEqual({onTime: oracle.onTime, after: oracle.after});
      const seeded = await journey(true);
      expect(seeded.onTime[1][1]).toBe('12');
      expect(oracle.onTime[1][1]).toBe('0');
      expect(seeded.after[1]).toContain(oracle.onTime[1][2]);
      console.log(`${mode} callback-count seed refused: the departure reads 12 at +720 s and remains at +721 s`);
    } finally {
      await browser.close();
      site.stop(true);
    }
  }, 15_000);

  test.skipIf(!publication)(`${mode} advances on the browser timer`, async () => {
    const site = serve(join(publication, mode));
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage();
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      await page.goto(site.url.href);
      const first = page.locator(countdown('mv-south')).first();
      expect(await first.textContent()).toBe('12');
      await page.waitForFunction(selector => document.querySelector(selector)?.textContent === '11',
        countdown('mv-south'), {timeout: 75_000});
      expect(await first.textContent()).toBe('11');
      expect(errors).toEqual([]);
    } finally {
      await browser.close();
      site.stop(true);
    }
  }, 85_000);
}
