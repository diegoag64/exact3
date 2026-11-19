// LLP 1177.023 step 2. Only this test serves the transpiled module.
import { expect, test } from 'bun:test';
import { join } from 'node:path';
import { cdpBrowser } from '../../tools/browser/launch.mjs';
import { fixtureReady } from './support/browser.mjs';

const control = process.env.EXACT_APP_DATA_TRIAL;
const source = new URL('../../apps/web-fixture/data/app.ts', import.meta.url);
const sizes = [131072, 1048576, 8388608];

test.skipIf(!control)('main-thread app data baseline', async () => {
  const module = new Bun.Transpiler({ loader: 'ts' }).transformSync(await Bun.file(source).text());
  const files = new Map([
    ['/', 'index.html'], ['/answer/', 'answer/index.html'], ['/404', '404.html'],
  ]);
  const serve = trial => Bun.serve({
    hostname: '127.0.0.1', port: 0,
    fetch(request) {
      const path = new URL(request.url).pathname;
      if (trial && path === '/trial.mjs') {
        return new Response(module, { headers: { 'content-type': 'text/javascript' } });
      }
      const file = files.get(path);
      return file ? new Response(Bun.file(join(control, file))) : new Response(null, { status: 404 });
    },
  });
  const product = serve(false), trial = serve(true);
  const browser = await cdpBrowser();
  try {
    expect((await fetch(new URL('trial.mjs', product.url))).status).toBe(404);
    for (const path of files.keys()) {
      expect(await (await fetch(new URL(path, product.url))).text()).not.toContain('<script');
    }
    expect((await fetch(new URL('trial.mjs', trial.url))).status).toBe(200);
    async function page(path) {
      const { sessionId, targetId } = await browser.page(new URL(path, trial.url).href);
      const call = (method, params) => browser.cdp.send(method, params, sessionId);
      const evaluate = async expression => {
        const result = await call('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
        if (result.exceptionDetails) throw Error(JSON.stringify(result.exceptionDetails));
        return result.result.value;
      };
      await fixtureReady({ evaluate }, path, 'Boolean(document.querySelector("main"))');
      return { call, evaluate, close: () => browser.cdp.send('Target.closeTarget', { targetId }) };
    }
    const quiet = await page('/');
    expect(await quiet.evaluate('document.querySelector("h1").textContent')).toBe('Quiet page');
    await quiet.close();

    const measurements = [];
    const median = rows => Object.fromEntries(Object.keys(rows[0]).map(key =>
      [key, rows.map(row => row[key]).sort((a, b) => a - b)[Math.floor(rows.length / 2)]]));
    for (const size of sizes) {
      const cold = [], warm = [], input = [];
      for (let repeat = 0; repeat < 5; repeat++) {
        const answer = await page('/answer/');
        try {
          const setup = await answer.evaluate(`(async () => {
            const ready = performance.now();
            const { countLetters } = await import('/trial.mjs');
            const loaded = performance.now();
            const output = document.querySelector('[data-testid="data-answer"]');
            const painted = () => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
            const field = document.createElement('input');
            const echo = document.createElement('output');
            document.querySelector('main').append(field, echo);
            field.addEventListener('input', event => {
              echo.textContent = field.value;
              globalThis.trialInput = painted().then(() => ({ text: echo.textContent,
                presentedMs: performance.now() - event.timeStamp, trusted: event.isTrusted }));
            });
            field.focus();
            globalThis.trialRun = async (text, start = performance.now()) => {
              const before = performance.now();
              const request = JSON.stringify([text]);
              const args = JSON.parse(request);
              const encoded = performance.now();
              const reply = countLetters(...args);
              const answered = performance.now();
              output.textContent = JSON.parse(JSON.stringify(reply));
              const applied = performance.now();
              await painted();
              return { answer: output.textContent, encodeMs: encoded - before,
                moduleMs: answered - encoded, applyMs: applied - answered,
                answerMs: performance.now() - start };
            };
            return { moduleLoadMs: loaded - ready, ...await trialRun('aaaaaabc', ready) };
          })()`);
          const { answer: value, ...times } = setup;
          expect(value).toBe('6');
          cold.push(times);

          const observation = await answer.evaluate(`(async () => {
            const { countLetters } = await import('/trial.mjs');
            const text = 'aaaaaabc'.repeat(${size / 8});
            function work(run) {
              let visits = 0;
              const observed = { length: text.length, charCodeAt(index) {
                visits++;
                return text.charCodeAt(index);
              }};
              const value = run(observed);
              return { visits, value };
            }
            const observed = work(countLetters);
            const seed = work(arg => { countLetters(arg); return countLetters(arg); });
            return { observed, seed, changed: await trialRun(text) };
          })()`);
          const accepts = ({ visits, value }) => visits === size && value === size * 3 / 4;
          expect(accepts(observation.observed)).toBe(true);
          expect(observation.seed.visits).toBe(2 * size);
          expect(accepts(observation.seed)).toBe(false);
          const { answer: changed, ...changedTimes } = observation.changed;
          expect(changed).toBe(String(size * 3 / 4));
          warm.push(changedTimes);

          await answer.evaluate(`globalThis.longAnswer = new Promise(resolve => setTimeout(() =>
            resolve(trialRun('aaaaaabc'.repeat(${size / 8}))), 0)); true`);
          const keyStart = performance.now();
          await answer.call('Input.dispatchKeyEvent', {type: 'keyDown', key: 'x', code: 'KeyX', text: 'x'});
          await answer.call('Input.dispatchKeyEvent', {type: 'keyUp', key: 'x', code: 'KeyX'});
          const key = await answer.evaluate('trialInput');
          expect(key).toMatchObject({ text: 'x', trusted: true });
          expect((await answer.evaluate('longAnswer')).answer).toBe(String(size * 3 / 4));
          input.push({ presentedMs: key.presentedMs, driverMs: performance.now() - keyStart });
        } finally { await answer.close(); }
      }
      measurements.push({ units: size, visits: size, seedVisits: size * 2, cold: median(cold),
        warm: median(warm), input: median(input) });
    }
    console.log('APP_DATA_TRIAL', JSON.stringify({ moduleBytes: Buffer.byteLength(module), measurements }));
  } finally {
    await browser.close();
    product.stop(true);
    trial.stop(true);
  }
}, 45000);
