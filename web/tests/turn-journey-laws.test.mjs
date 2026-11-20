import {expect, test} from 'bun:test';
import {journeyFailures, sizes} from './turn-journey-laws.mjs';

for (const [law, metric, value] of [
  ['unrelated rows', 'rows', 1],
  ['one evaluation per derive', 'repeatedDerives', 1],
  ['one turn', 'turns', 2],
  ['presentation', 'ms', 266],
]) {
  test('the journey law refuses ' + law, () => {
    const rows = sizes.map(n => ({
      mode: 'development', n, action: 'shown-type', sample: 0, presentedMs: 16, scriptMs: 1,
      counts: {scheduling: 4, invalidation: 2, derives: 1, bindings: 1, writes: 1,
        rows: 0, copies: 0, generated: 0, turns: 1, repeatedDerives: 0, unchangedBindings: 0},
    }));
    expect(journeyFailures(rows)).toEqual([]);
    const last = rows.at(-1);
    if (metric === 'ms') last.presentedMs += 250;
    else last.counts[metric] = value;
    expect(journeyFailures(rows)).toEqual([
      {mode: 'development', action: 'shown-type', n: 1024, law, metric, value},
    ]);
  });
}
