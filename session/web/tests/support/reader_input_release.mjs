import assert from 'node:assert/strict';
import {pathToFileURL} from 'node:url';
import {cdpBrowser} from '../../../../tools/browser/launch.mjs';

const browser = await cdpBrowser({args: ['--no-sandbox']});
try {
  const {sessionId} = await browser.page();
  const call = (method, params = {}) => browser.cdp.send(method, params, sessionId);
  const evaluate = async expression => {
    const reply = await call('Runtime.evaluate', {expression, returnByValue: true});
    assert.equal(reply.exceptionDetails, undefined);
    return reply.result.value;
  };
  await call('Page.enable');
  await call('Page.addScriptToEvaluateOnNewDocument', {source: `
    self.stopped = self.trusted = 0;
    addEventListener('beforeinput', event => {
      if (event.isTrusted) self.stopped++;
      event.stopPropagation();
    }, true);
    addEventListener('input', event => {
      if (event.isTrusted) self.trusted++;
    }, true);
  `});
  const url = pathToFileURL(process.argv[2]).href;
  await call('Page.navigate', {url});
  for (let check = 0; check < 100; check++) {
    if (await evaluate(`location.href === ${JSON.stringify(url)} && document.readyState === 'complete'`)) break;
    await Bun.sleep(10);
  }
  assert.equal(await evaluate("document.querySelector('[data-testid=status]').textContent"), 'Ready');
  for (const [index, id, text] of [[1, 'plain', 'meeting notes'], [2, 'pin', '0731']]) {
    const field = `document.querySelector('[data-testid=${id}]')`;
    await evaluate(`${field}.focus(); ${field}.select()`);
    await call('Input.insertText', {text});
    assert.deepEqual(
      await evaluate(`[${field}.value, document.querySelector('[data-testid=status]').textContent, self.stopped, self.trusted]`),
      [text, 'Changed', index, index],
    );
  }
} finally {
  await browser.close();
  await browser.cdp.send('Browser.close').catch(() => {});
}
