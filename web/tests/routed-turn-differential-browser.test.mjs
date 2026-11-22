import { expect, test } from 'bun:test';
import { compare } from './routed-turn-differential/compare.mjs';
import { audit, shortest, signature } from './support/differential.mjs';
import './reply-differential-browser.test.mjs';

test('a refused turn and a stale projection both survive shortest-prefix reduction', () => {
  const before = { url:'/', state:{cart:'0'}, sections:[], exceptions:0 };
  const after = { ...before, url:'/item/a', state:{cart:'1'} };
  const trace = { fixture:'shop', mode:'development', seed:'first', steps:[{op:'open'},{op:'open'}],
    frames:[before, {...before, exceptions:1}, {...before, exceptions:2}] };
  const rows = shortest(compare(trace, [before, {...after, accepted:true}, {...after, accepted:true}]));
  expect(rows.map(({cause, step}) => [cause, step])).toEqual([
    ['accepted state',1], ['caught turn exception',1], ['refused accepted turn',1], ['url',1],
  ]);
  const known = rows.map(signature);
  expect(audit(known, known, 'routed-turn')).toEqual([]);
  expect(audit([], known, 'routed-turn')).toHaveLength(4);
  expect(audit(known, [], 'routed-turn')).toHaveLength(4);
});

test('generated routed turns agree with the runner except the awaited prefixes', async () => {
  const { run } = await import('./routed-turn-differential/run.mjs');
  const { seedJobs, verifySeeds } = await import('./routed-turn-differential/seeds.mjs');
  const { defaultSeeds, fixtures, tabCounts, rowCounts, lifetimes } = await import('./routed-turn-differential/generate.mjs');
  const requested = Number(process.env.EXACT_ROUTED_TURN_SEEDS ?? defaultSeeds.length);
  expect(Number.isSafeInteger(requested) && requested >= 0).toBe(true);
  const seeds = Math.max(defaultSeeds.length,requested);
  const report = process.env.EXACT_ROUTED_TURN_REPORT ?? 'target/routed-turn-differential.md';
  const generated = await fixtures();
  const acceptedFloor = tabCounts.length * rowCounts.length * lifetimes.length + 1;
  expect(generated).toHaveLength(acceptedFloor);
  const result = await run({generated,seeds,report,seededJobs:seedJobs(generated),verifySeeds});
  expect(result.problems, `${report} lists every disagreement or stale prefix`).toEqual([]);
  expect(result.summary.publications).toBe(acceptedFloor * 2);
}, 600000);
