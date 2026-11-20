import { expect, test } from 'bun:test';
import { join } from 'node:path';
import { cdpBrowser, suiteBrowser } from '../../../tools/browser/launch.mjs';

const publication = process.env.EXACT_CALTRAIN_SITE;
const settleFrames = () => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
const nativeBrowser = () => suiteBrowser('chromium', {needs: ['bfcache'], ignoreDefaultArgs: ['--disable-back-forward-cache']});

function seedOnce(text, anchor, replacement) {
  const parts = text.split(anchor);
  expect(parts.length).toBe(2);
  return parts.join(replacement);
}

function lifecycleSite(path, prerender = false, seed) {
  const preview = Promise.withResolvers();
  const site = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    async fetch(request) {
      const pathname = new URL(request.url).pathname;
      const headers = {'content-type': 'text/html'};
      if (pathname === '/outside') {
        const rules = prerender ? '<script type="speculationrules">{"prerender":[{"source":"list","urls":["/"]}]}</script><script>setTimeout(()=>document.querySelector("a").click(),1600);</script>' : '';
        return new Response(`<!doctype html>${rules}<a href="/">Open page</a>`, {headers});
      }
      if (pathname === '/' && request.headers.get('sec-purpose')?.includes('prerender')) preview.resolve();
      const file = pathname === '/' ? 'index.html' : pathname === '/detail'
        ? 'detail/index.html' : /^\/regions\/[0-9a-f]{64}\.js$/.test(pathname) ? pathname.slice(1) : null;
      if (!file) return new Response(null, {status: 404});
      if (file.endsWith('.js')) headers['content-type'] = 'text/javascript';
      const asset = Bun.file(join(path, file));
      if (pathname !== '/' || (!prerender && !seed)) return new Response(asset, {headers});
      let body = await asset.text();
      if (seed) body = seed(body);
      if (prerender) body = seedOnce(body, '</head>', '<script>document.addEventListener("prerenderingchange",()=>{self.previewElapsed=Number(document.querySelector("[data-testid=elapsed]").textContent);},{once:true});</script></head>');
      return new Response(body, {headers});
    },
  });
  return {site, preview: preview.promise};
}

for (const mode of ['release', 'development']) {
  test.skipIf(!publication)(`${mode} clears hover and reopens its frame queue after a real cache return`, async () => {
    const browser = await nativeBrowser();
    const readings = [];
    try {
      for (const rows of [8, 64]) {
        for (const probe of ['native', 'held', 'seed']) {
          const seed = probe === 'seed' ? text => seedOnce(text, 'function restoreHover(event){',
            'function restoreHover(event){return;') : undefined;
          const {site} = lifecycleSite(join(publication, `hover-${mode}-${rows}`), false, seed);
          const page = await browser.newPage();
          try {
            await page.addInitScript(() => {
              self.cacheReturns = 0;
              addEventListener('pageshow', e => { if (e.persisted) self.cacheReturns++; });
            });
            await page.goto(site.url.href);
            expect(await page.getByTestId('retained').count()).toBe(rows);
            await page.getByTestId('first').hover();
            await page.waitForFunction(() => document.querySelector('[data-testid=hot]').textContent === 'first');
            const before = Number(await page.getByTestId('count').textContent());
            // Simulate a pending frame that the platform discarded while freezing the page.
            const held = probe === 'native' ? 0 : await page.evaluate(() => {
              const native = requestAnimationFrame;
              let held = 0;
              self.requestAnimationFrame = callback => { held++; return 0xffff; };
              try {
                document.querySelector('[data-testid=second]').dispatchEvent(new PointerEvent('pointerenter', {pointerType: 'mouse'}));
              } finally {
                self.requestAnimationFrame = native;
              }
              return held;
            });
            expect(held).toBe(probe === 'native' ? 0 : 1);
            await page.goto(new URL('outside', site.url).href);
            await page.mouse.move(700, 600);
            const started = performance.now();
            await page.goBack({waitUntil: 'commit'});
            await page.waitForFunction(() => self.cacheReturns === 1);
            const cleared = await page.getByTestId('hot').textContent();
            await page.getByTestId('second').hover();
            await page.evaluate(settleFrames);
            const entered = await page.getByTestId('hot').textContent();
            const turns = Number(await page.getByTestId('count').textContent()) - before;
            readings.push([rows, probe, cleared, entered, turns]);
            console.log(JSON.stringify({mode, rows, probe, cleared, entered, turns, ms: performance.now() - started}));
          } finally {
            await page.context().close();
            site.stop(true);
          }
        }
      }
      expect(readings).toEqual([8, 64].flatMap(rows => [
        [rows, 'native', '', 'second', 2], [rows, 'held', '', 'second', 2], [rows, 'seed', 'first', 'first', 0],
      ]));
    } finally {
      await browser.close();
    }
  }, 20_000);

  test.skipIf(!publication)(`${mode} starts the elapsed clock at real prerender activation`, async () => {
    const browser = await cdpBrowser({needs: ['perf']});
    const readings = [];
    try {
      for (const rows of [8, 64]) for (const fixture of ['clock-route', 'clock-detail']) for (const seeded of [false, true]) {
        const anchor = "if(document.prerendering)document.addEventListener('prerenderingchange',startClock,{once:true});else startClock();";
        const seed = seeded ? text => seedOnce(text, anchor, 'startClock();' + anchor) : undefined;
        const {site, preview} = lifecycleSite(join(publication, `${fixture}-${mode}-${rows}`), true, seed);
        try {
          // Attaching DevTools to the initial page disables prerendering in Chromium.
          const {targetId} = await browser.cdp.send('Target.createTarget', {
            url: new URL('outside', site.url).href, browserContextId: browser.browserContextId,
          });
          try {
            await Promise.race([preview, Bun.sleep(5000).then(() => { throw Error('Chromium did not request a prerender'); })]);
            await Bun.sleep(1700);
            const {sessionId} = await browser.cdp.send('Target.attachToTarget', {targetId, flatten: true});
            const evaluate = async expression => {
              const {result, exceptionDetails} = await browser.cdp.send('Runtime.evaluate', {
                expression, returnByValue: true, awaitPromise: true,
              }, sessionId, 4000);
              if (exceptionDetails) throw Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
              return result.value;
            };
            const initial = await evaluate('({activation:performance.getEntriesByType("navigation")[0].activationStart,elapsed:self.previewElapsed,rows:document.querySelectorAll("[data-testid=retained]").length})');
            expect(initial.activation).toBeGreaterThan(1000);
            expect(initial.rows).toBe(rows);
            if (fixture === 'clock-detail') await evaluate('document.querySelector("[data-testid=link]").click()');
            const reading = await evaluate(`new Promise(resolve=>{
              const poll=()=>{
                const elapsed=Number(document.querySelector("[data-testid=elapsed]").textContent);
                if(elapsed>0)resolve({elapsed,sinceActivation:performance.now()-performance.getEntriesByType("navigation")[0].activationStart});
                else setTimeout(poll,20);
              };poll();
            })`);
            readings.push([rows, fixture, seeded, initial.elapsed, reading.elapsed <= reading.sinceActivation + 300]);
            console.log(JSON.stringify({mode, rows, fixture, seeded, initial, ...reading}));
          } finally {
            await browser.cdp.send('Target.closeTarget', {targetId});
          }
        } finally {
          site.stop(true);
        }
      }
      expect(readings).toEqual([8, 64].flatMap(rows => ['clock-route', 'clock-detail'].flatMap(fixture => [
        [rows, fixture, false, 0, true], [rows, fixture, true, 0, false],
      ])));
    } finally {
      await browser.close();
    }
  }, 45_000);
}
