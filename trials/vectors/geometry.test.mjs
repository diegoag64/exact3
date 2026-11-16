// The record's geometry against Chrome's, for every shape of the corpus,
// and each path seed refused through the same comparison.
import { afterAll, beforeAll, expect, test } from 'bun:test';
import { compare, geometry, openCorpus, records, tolerance } from './browser.mjs';

let page, chrome;
beforeAll(async () => { page = await openCorpus(); chrome = await geometry(page); }, 300000);
afterAll(async () => { await page?.close(); });

test('every shape matches Chrome within tolerance', () => {
  const corpus = records();
  expect(corpus.refusals).toEqual([]);
  const { compared, failures, worst } = compare(corpus, chrome);
  console.log(`compared ${compared} shapes; worst ${JSON.stringify(worst)}; tolerance ${JSON.stringify(tolerance)}`);
  expect(compared).toBeGreaterThanOrEqual(100);
  expect(Object.keys(chrome).length).toBe(compared);
  expect(failures).toEqual([]);
}, 120000);

for (const [seed, shape] of [['sweep', 'case-arc-01-0'], ['relative', 'case-relative-lines-0'], ['close', 'case-closed-triangle-0']]) {
  test(`the ${seed} seed is refused`, () => {
    const { failures } = compare(records(seed), chrome);
    expect(failures.some(f => f.startsWith(`${shape}:`))).toBe(true);
  }, 120000);
}
