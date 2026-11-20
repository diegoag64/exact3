import { expect, test } from 'bun:test';
import { join } from 'node:path';
import { suiteBrowser } from '../../../tools/browser/launch.mjs';
import { interceptPublication, serve } from './support.mjs';

const publication = process.env.EXACT_CALTRAIN_SITE;
const sample = 'const $clockAt=c.now()-$clockOrigin;';

function instrumentClock() {
  let now = 0, reads = 0, timer;
  globalThis.exactClock = {
    now: () => { reads++; return now; },
    set: next => { timer = next; return 1; },
    clear: () => { timer = undefined; },
  };
  globalThis.advanceClock = at => { now = at; return timer !== undefined; };
  globalThis.fireTimer = at => {
    now = at;
    const before = reads, started = performance.now();
    if (!timer) throw Error('The published timer did not arm');
    timer();
    return {reads: reads - before, ms: performance.now() - started};
  };
}

for (const mode of ['release', 'development']) {
  test.skipIf(!publication)(`${mode} timer reads are bounded independently of retained rows`, async () => {
    const browser = await suiteBrowser();
    try {
      for (const rows of [8, 64]) {
        const site = serve(join(publication, `clock-${mode}-${rows}`));
        try {
          for (const seeded of [false, true]) {
            const page = await browser.newPage();
            try {
              await page.addInitScript(instrumentClock);
              if (seeded) await interceptPublication(page, site.url.href, sample, sample + 'for(let i=0;i<8;i++)c.now();');
              const errors = [];
              page.on('pageerror', error => errors.push(error.message));
              await page.goto(site.url.href);
              expect(await page.getByTestId('retained').count()).toBe(rows);
              expect(await page.getByTestId('elapsed').textContent()).toBe('0');
              const {reads, ms} = await page.evaluate(() => globalThis.fireTimer(32_000));
              expect(await page.getByTestId('elapsed').textContent()).toBe('32000');
              expect(await page.getByTestId('delta').textContent()).toBe('0');
              expect(errors).toEqual([]);
              // One action sample plus the existing scheduler and turn machinery.
              expect(reads <= 6, `${reads} reads at ${rows} retained rows with seed=${seeded}`).toBe(!seeded);
              console.log(JSON.stringify({mode, rows, reads, ms, seeded}));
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
  test.skipIf(!publication)(`${mode} clock stays monotonic across same-document navigation`, async () => {
    const browser = await suiteBrowser();
    try {
      for (const rows of [8, 64]) {
        const site = serve(join(publication, `clock-route-${mode}-${rows}`));
        try {
          // Release starts with the deferred entry. Development starts with the full session.
          for (const seeded of mode === 'release' ? [false, true] : [false]) {
            const page = await browser.newPage();
            try {
              const errors = [], chunks = [];
              let replacements = 0;
              page.on('pageerror', error => errors.push(error.message));
              page.on('request', request => {
                if (new URL(request.url()).pathname.startsWith('/regions/')) chunks.push(request.url());
              });
              await page.addInitScript(instrumentClock);
              if (seeded) {
                await page.route('**/regions/*.js', async route => {
                  const response = await route.fetch();
                  const anchor = '$clockOrigin=r._exactClockOrigin??=c.now();';
                  const html = await response.text();
                  const parts = html.split(anchor);
                  if (parts.length > 2) throw Error('More than one continuation clock origin');
                  replacements += parts.length - 1;
                  await route.fulfill({response, body: parts.join('$clockOrigin=r._exactClockOrigin=c.now();')});
                });
              }
              await page.goto(site.url.href);
              expect(await page.getByTestId('retained').count()).toBe(rows);
              const before = await page.evaluate(() => globalThis.fireTimer(6000));
              expect(await page.getByTestId('elapsed').textContent()).toBe('6000');
              await page.getByTestId('link').click();
              await page.getByTestId('detail').waitFor();
              expect(await page.getByTestId('elapsed').textContent()).toBe('6000');
              const after = await page.evaluate(() => globalThis.fireTimer(7000));
              expect(await page.getByTestId('elapsed').textContent()).toBe(seeded ? '1000' : '7000');
              expect(before.reads <= 6 && after.reads <= 6).toBe(true);
              expect(new Set(chunks).size).toBe(mode === 'release' ? 3 : 0);
              expect(chunks.length).toBeLessThanOrEqual(mode === 'release' ? 4 : 0);
              expect(replacements).toBe(seeded ? 1 : 0);
              expect(errors).toEqual([]);
              console.log(JSON.stringify({mode, rows, seeded, before, after, chunks: chunks.length}));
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
  test.skipIf(!publication)(`${mode} detail-only clock includes time on Home`, async () => {
    const browser = await suiteBrowser();
    try {
      for (const rows of [8, 64]) {
        const site = serve(join(publication, `clock-detail-${mode}-${rows}`));
        try {
          for (const probe of mode === 'release' ? ['fake', 'seed', 'native'] : ['fake', 'native']) {
            const fake = probe !== 'native';
            if (!fake && rows === 64) continue;
            const page = await browser.newPage();
            try {
              const chunks = [], errors = [];
              page.on('pageerror', error => errors.push(error.message));
              page.on('request', request => {
                if (new URL(request.url()).pathname.startsWith('/regions/')) chunks.push(request.url());
              });
              if (fake) await page.addInitScript(instrumentClock);
              if (probe === 'seed') await interceptPublication(page, site.url.href,
                'r._exactClockOrigin=globalThis.exactClock?.now()??performance.now();', 'void 0;');
              await page.goto(site.url.href);
              expect(await page.getByTestId('retained').count()).toBe(rows);
              await page.getByTestId('count').click();
              expect(await page.getByTestId('count').textContent()).toBe('1');
              if (fake) expect(await page.evaluate(() => advanceClock(6000))).toBe(false);
              else await page.waitForFunction(() => performance.now() >= 1600);
              await page.getByTestId('link').click();
              await page.getByTestId('detail').waitFor();
              if (fake) {
                const reading = await page.evaluate(() => fireTimer(7000));
                expect(await page.getByTestId('elapsed').textContent()).toBe(probe === 'seed' ? '1000' : '7000');
                expect(reading.reads).toBeLessThanOrEqual(6);
                console.log(JSON.stringify({mode, rows, probe, ...reading, chunks: chunks.length}));
              } else {
                await page.waitForFunction(() => Number(document.querySelector('[data-testid=elapsed]').textContent) > 0);
                expect(Number(await page.getByTestId('elapsed').textContent())).toBeGreaterThan(2100);
              }
              expect(new Set(chunks).size).toBe(mode === 'release' ? 3 : 0);
              expect(errors).toEqual([]);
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
