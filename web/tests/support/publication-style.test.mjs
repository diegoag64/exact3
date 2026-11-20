import assert from 'node:assert/strict';
import { test } from 'bun:test';
import { cdpBrowser } from '../../../tools/browser/launch.mjs';
import { publicationStyle, styleDifferences } from './publication-style.mjs';

test('a publication style record reads matching declarations and named inherited values', async () => {
  const browser = await cdpBrowser();
  try {
    const { sessionId } = await browser.page();
    const read = async padding => {
      const html = `<style>
        body { color: rgb(12, 34, 56); font-size: 24px }
        .other { margin: 99px }
        :is(.target, .other)::before { content: 'outside the element' }
        @layer test { .target { --ink: blue; background-color: var(--ink) } }
        @media screen { .target { padding-top: ${padding}px } }
        @media print { .target { margin: 99px } }
        @supports (display: grid) { .target { display: grid } }
      </style><div class="target" style="opacity: 0.5">Target</div>`;
      const { result, exceptionDetails } = await browser.cdp.send('Runtime.evaluate', {
        expression: `(() => {
          document.open(); document.write(${JSON.stringify(html)}); document.close();
          return (${publicationStyle})(document.querySelector('.target'), ['color']);
        })()`, returnByValue: true,
      }, sessionId);
      assert.equal(exceptionDetails, undefined);
      return result.value;
    };
    const expected = {
      '--ink': 'blue', 'background-color': 'rgb(0, 0, 255)', color: 'rgb(12, 34, 56)',
      display: 'grid', opacity: '0.5', 'padding-top': '12px',
    };
    assert.equal(JSON.stringify(await read(12)), JSON.stringify(expected));
    assert.deepEqual(styleDifferences(await read(13), expected), [
      { property: 'padding-top', expected: '12px', actual: '13px' },
    ]);
  } finally {
    await browser.close();
  }
});
