import {test, expect} from 'bun:test';
import {cdpBrowser, chromiumSandboxArgs} from '../../tools/browser/launch.mjs';
import {fixtureReady, fixtureDeadlineMs} from './support/browser.mjs';

test('the browser sandbox follows the environment', () => {
  expect(chromiumSandboxArgs({})).toEqual([]);
  expect(chromiumSandboxArgs({CHROME_NO_SANDBOX:'1'})).toEqual(['--no-sandbox']);
  expect(() => chromiumSandboxArgs({CHROME_NO_SANDBOX:'yes'})).toThrow('CHROME_NO_SANDBOX');
});

test('a real fixture signals readiness and a never-ready seed names its deadline', async () => {
  const browser = await cdpBrowser();
  const {targetId, sessionId} = await browser.page();
  const page = {evaluate: async expression => {
    const result = await browser.cdp.send('Runtime.evaluate', {expression, returnByValue:true, awaitPromise:true}, sessionId);
    if (result.exceptionDetails) throw Error(JSON.stringify(result.exceptionDetails));
    return result.result.value;
  }};
  try {
    await page.evaluate('globalThis.fixtureSignal=false;requestAnimationFrame(()=>fixtureSignal=true)');
    await fixtureReady(page, 'ready fixture', 'globalThis.fixtureSignal');
    await expect(fixtureReady(page, 'never-ready seed', 'false'))
      .rejects.toThrow(`never-ready seed did not become ready within ${fixtureDeadlineMs} ms`);
  } finally {
    await browser.cdp.send('Target.closeTarget', {targetId});
    await browser.close();
  }
}, 30000);
