import { expect, test } from 'bun:test';
import { join } from 'node:path';
import { suiteBrowser } from '../../../tools/browser/launch.mjs';
import { interceptPublication, leaves, serve } from './support.mjs';

const publication = process.env.EXACT_CALTRAIN_SITE;
const oracle = publication && await Bun.file(join(publication, 'runner.json')).json();

for (const mode of ['release', 'development']) {
  test.skipIf(!publication)(`${mode} station hover matches the runner with a real pointer`, async () => {
    const site = serve(join(publication, mode));
    const browser = await suiteBrowser();
    try {
      const page = await browser.newPage();
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      await page.goto(new URL('stations', site.url).href);
      await page.getByTestId('station-sf').hover();
      expect(await leaves(page, 'station-hot-sf')).toEqual(oracle.hovered);
      await page.getByTestId('station-search').hover();
      expect(await leaves(page, 'row-sf')).toEqual(oracle.hovered);
      expect(await page.getByTestId('station-hot-sf').count()).toBe(0);
      expect(errors).toEqual([]);
    } finally {
      await browser.close();
      site.stop(true);
    }
  }, 15_000);

  test.skipIf(!publication)(`${mode} hover delivers the latest sample once per frame`, async () => {
    const browser = await suiteBrowser();
    try {
      for (const rows of [8, 64]) {
        const site = serve(join(publication, `hover-${mode}-${rows}`));
        try {
          for (const seeded of [false, true]) {
            const page = await browser.newPage();
            try {
              if (seeded) {
                const anchor = 'function queueHover(node,deliver,event){';
                await interceptPublication(page, site.url.href, anchor,
                  anchor + "deliver(event);return;");
              }
              const errors = [];
              page.on('pageerror', error => errors.push(error.message));
              await page.goto(site.url.href);
              expect(await page.getByTestId('retained').count()).toBe(rows);
              await page.mouse.move(700, 600);
              const {work, ms} = await page.evaluate(async () => {
                const count = () => Number(document.querySelector('[data-testid="count"]').textContent);
                await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
                const before = count();
                const start = performance.now();
                const send = (id, type, pointerType = 'mouse') => {
                  document.querySelector(`[data-testid="${id}"]`).dispatchEvent(new PointerEvent(type, {pointerType}));
                };
                send('first', 'pointerenter');
                send('first', 'pointerleave');
                send('second', 'pointerenter');
                send('second', 'pointerleave', 'touch');
                await new Promise(requestAnimationFrame);
                return {work: count() - before, ms: performance.now() - start};
              });
              expect(work).toBe(seeded ? 3 : 1);
              expect(await page.getByTestId('hot').textContent()).toBe('second');
              expect(errors).toEqual([]);
              console.log(JSON.stringify({mode, rows, seeded, turns: work, ms}));
            } finally {
              await page.context().close();
            }
          }
        } finally {
          site.stop(true);
        }
      }
    } finally {
      await browser.close();
    }
  }, 15_000);
}

for (const mode of ['release', 'development']) {
  test.skipIf(!publication)(`${mode} shares the hover queue through handoff and settles removed targets`, async () => {
    const browser = await suiteBrowser();
    try {
      const failures = [];
      for (const rows of [8, 64]) {
        const site = serve(join(publication, `hover-route-${mode}-${rows}`));
        const page = await browser.newPage();
        try {
          const errors = [], chunks = [];
          page.on('pageerror', error => errors.push(error.message));
          page.on('request', request => {
            if (new URL(request.url()).pathname.startsWith('/regions/')) chunks.push(request.url());
          });
          await page.goto(site.url.href);
          expect(await page.getByTestId('retained').count()).toBe(rows);
          await page.getByTestId('first').evaluate(node => { self.oldHoverTarget = node; });
          await page.getByTestId('link').evaluate(node => node.click());
          await page.getByTestId('second').waitFor();
          expect(await page.getByTestId('first').evaluate(node => node === self.oldHoverTarget)).toBe(true);
          expect(new Set(chunks).size).toBe(mode === 'release' ? 3 : 0);

          const result = await page.evaluate(async () => {
            const element = id => document.querySelector(`[data-testid="${id}"]`);
            const count = () => Number(element('count').textContent);
            const send = (id, type, pointerType = 'mouse') => element(id).dispatchEvent(new PointerEvent(type, {pointerType}));
            const frame = () => new Promise(requestAnimationFrame);
            const readings = [];
            async function check(name, perform) {
              const before = count(), start = performance.now();
              perform();
              await frame();
              readings.push({name, turns: count() - before, hot: element('hot').textContent, ms: performance.now() - start});
            }

            await check('handoff', () => {
              send('first', 'pointerenter');
              send('first', 'pointerleave');
              send('second', 'pointerenter');
            });
            await check('retire hot', () => element('retire').click());
            element('restore').click();
            await check('enter first', () => send('first', 'pointerenter'));
            await check('retire pending enter', () => {
              send('first', 'pointerleave');
              send('second', 'pointerenter');
              element('retire').click();
            });
            await check('mouse enter', () => send('first', 'pointerenter'));
            await check('touch leave', () => send('first', 'pointerleave', 'touch'));
            await check('touch enter', () => send('first', 'pointerenter', 'touch'));
            return readings;
          });
          const expected = [['handoff', 1, 'second'], ['retire hot', 1, ''], ['enter first', 1, 'first'],
            ['retire pending enter', 1, ''], ['mouse enter', 1, 'first'], ['touch leave', 1, ''], ['touch enter', 0, '']];
          const readings = result.map(({name, turns, hot}) => [name, turns, hot]);
          if (JSON.stringify(readings) !== JSON.stringify(expected)) failures.push({rows, readings});
          expect(errors).toEqual([]);
          console.log(JSON.stringify({mode, rows, result}));
        } finally {
          await page.context().close();
          site.stop(true);
        }
      }
      expect(failures).toEqual([]);
    } finally {
      await browser.close();
    }
  }, 15_000);
}
