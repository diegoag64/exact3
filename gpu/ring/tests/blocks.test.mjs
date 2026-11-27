import { assertBunVersion } from '../../../game/web/bun-pin.mjs';
assertBunVersion();
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { settings, order, statistics, verdict, addDeferred, measureBlocks } from './blocks.mjs';
import { validateProcess } from './blocks-run.mjs';

const refusals = [];
function refuses(name, check, pattern) {
  assert.throws(check, pattern); refusals.push(name);
}
assert.deepEqual(settings, { warmup: 100, blocks: 40, frames: 50 });
const receipt = { settings, blocks: Array(480), timingSha256: 'current' };
validateProcess(receipt, 'current');
refuses('stale-measurement', () => validateProcess(receipt, 'changed'), /unchanged timing code/);
refuses('short-measurement', () => validateProcess({ ...receipt, blocks: Array(479) }, 'current'), /480 blocks/);
assert.deepEqual(order(0, false), ['ring', 'web']);
assert.deepEqual(order(1, false), ['web', 'ring']);
assert.deepEqual(order(0, true), ['ring', 'web', 'floor']);
assert.deepEqual(order(1, true), ['floor', 'web', 'ring']);
const samples = Array.from({ length: 40 }, (_, i) => 40 - i);
assert.deepEqual(statistics(samples), { median: 20.5, q1: 10.75, q3: 30.25, least: 1 });
refuses('missing-block', () => statistics(samples.slice(1), 40), /40 blocks/);
refuses('nonfinite-time', () => statistics([...samples.slice(1), NaN]), /finite/);
refuses('negative-time', () => statistics([-1]), /nonnegative/);
const process = (r, w) => ({ ring: Array(40).fill(r), web: Array(40).fill(w) });
assert.equal(verdict([process(1, 2), process(2, 2), process(3, 2)]).verdict, 'PASS');
assert.equal(verdict([process(1, 2), process(3, 2), process(3, 2)]).verdict, 'MISSED');
// Two close wins cannot overrule the median of all blocks.
const unequal = [process(100, 101), process(200, 201), process(1000, 1)];
assert.equal(verdict(unequal).verdict, 'MISSED');
refuses('missing-process', () => verdict([process(1, 2)]), /three processes/);

const block = { key: 'x', frames: 50, submitMs: 15, pollMs: 1 };
const mark = (name, ts) => ({ name: `gpuring:x:${name}`, ts, pid: 1, tid: 2, ph: 'I' });
const task = (ts, dur, tid = 2) => ({ name: 'RunMicrotasks', ts, dur, tdur: dur, pid: 1, tid, ph: 'X' });
const trace = [mark('start', 1000), task(2000, 500), task(2000, 1000, 9), mark('end', 5000)];
const result = addDeferred([block], trace)[0];
assert.equal(result.microtaskUs, 10);
assert.equal(result.submitUs, 300);
assert.equal(result.pollUs, 20);
assert.equal(result.totalUs, 330);
assert.equal(addDeferred([block], [...trace, { ...task(3000, undefined), ph: 'I' }])[0].instantMicrotaskBatches, 1);
refuses('missing-trace-mark', () => addDeferred([block], trace.slice(1)), /trace marks/);
refuses('duplicate-trace-mark', () => addDeferred([block], [...trace, trace[0]]), /trace marks/);
refuses('straddling-microtask', () => addDeferred([block], [...trace, task(4500, 1000)]), /straddles/);
refuses('missing-microtask-duration', () => addDeferred([block], [...trace, task(3000, undefined)]), /duration/);

async function exercise(seed = '', measure = measureBlocks) {
  const events = [], marks = []; let time = 0;
  const implementations = Object.fromEntries(['ring', 'web', 'floor'].map(name => [name, {
    submit(id) { events.push([name, 'submit', id]); time += 0.3; },
    poll() { events.push([name, 'poll']); time += 0.05; return []; },
    pending() { return false; },
    verify(_batches, ids) { events.push([name, 'verify', ids.length]); },
  }]));
  const measured = await measure(implementations, 'fixture', {
    now: () => time, mark: key => marks.push([key, events.length]), schedule: fn => queueMicrotask(fn),
  }, { ...settings, ...(seed === 'short-block' ? { frames: 1 } : {}), ...(seed === 'no-warmup' ? { warmup: 0 } : {}) });
  for (const name of Object.keys(implementations)) {
    const submits = events.filter(e => e[0] === name && e[1] === 'submit');
    assert.equal(submits.length, 2100, '100 warmups and 2000 timed submissions');
    assert.equal(new Set(submits.map(e => e[2])).size, 2100, 'unique submission identities');
  }
  const chunks = events.filter(e => e[1] === 'verify');
  assert.deepEqual(chunks.slice(0, 3).map(e => e[2]), [100, 100, 100], 'warmup frames');
  assert.deepEqual(chunks.slice(3).map(e => e[0]), Array.from({ length: 40 }, (_, i) => order(i, true)).flat());
  assert(chunks.slice(3).every(e => e[2] === 50), '50 consecutive submissions');
  for (let i = 0; i < marks.length; i += 2) {
    const between = events.slice(marks[i][1], marks[i + 1][1]);
    assert(between.slice(0, 50).every(e => e[1] === 'submit'), 'no draining inside the block');
  }
  assert.equal(measured.length, 120);
  assert(measured.every(b => Math.abs(b.submitMs - 15) < 1e-8));
}
await exercise();
for (const seed of ['short-block', 'no-warmup']) {
  await assert.rejects(exercise(seed), /100 warmups and 2000 timed submissions/); refusals.push(seed);
}
const source = await readFile(new URL('./blocks.mjs', import.meta.url), 'utf8');
for (const [seed, from, to, reason] of [
  ['fixed-first', 'order(block, !!implementations.floor)', "['ring', 'web', 'floor']", /deep-equal/],
  ['drain-inside-block', 'for (const id of submissions) implementation.submit(id);', 'for (const id of submissions) { implementation.submit(id); implementation.poll(); }', /no draining/],
  ['wrong-time-divisor', 'submitMs = now() - start', 'submitMs = (now() - start) / count', /false|truthy/],
]) {
  assert(source.includes(from), 'mutation target exists');
  const mutant = new Function(`${source.replace(from, to).replaceAll('export ', '')}\nreturn { measureBlocks };`)();
  await assert.rejects(exercise('', mutant.measureBlocks), reason); refusals.push(seed);
}
console.log(JSON.stringify({ status: 'PASS', retainedRefusals: refusals, count: refusals.length }));
