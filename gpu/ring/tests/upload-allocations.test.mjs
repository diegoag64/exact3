import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { countAllocations } from './allocations.mjs';
import { testSource } from './access.mjs';
import { source, fixture, live } from './upload-fixture.mjs';

const path = new URL('../../target/upload-fixes/allocated.mjs', import.meta.url);
await writeFile(path, countAllocations(testSource(source)).replaceAll("from './", "from '../../ring/"));
const api = await import(path.href);
export async function allocationLaw(n, selected = api) {
  const s = await fixture(selected), frame = live(n * 40), counts = {};
  try {
    await s.create(n * 40);
    for (let i = 0; i < 6; i++) { s.submit(frame); await s.settle(); }
    globalThis.ringAllocation = kind => { counts[kind] = (counts[kind] ?? 0) + 1; };
    for (let i = 0; i < 8; i++) {
      s.submit(frame);
      await s.deliver(); await s.microtasks();
    }
    globalThis.ringAllocation = null;
    const total = Object.values(counts).reduce((a, b) => a + b, 0);
    console.log(JSON.stringify({ poses: n, frames: 8, total, counts }));
    assert.equal(total, 8 * 8, 'ring-owned steady allocations');
  } finally { globalThis.ringAllocation = null; s.device.free(); await s.deliver(); }
}
for (const n of [8000, 64000]) test(`ring-owned steady allocations at ${n} poses`, () => allocationLaw(n));

test('one additional ring allocation per frame is refused', async () => {
  const needle = 'staged=work.objects;';
  assert(source.includes(needle));
  const path = new URL('../../target/upload-fixes/allocation-seed.mjs', import.meta.url);
  await writeFile(path, countAllocations(testSource(source.replace(needle, needle + 'void [];'))).replaceAll("from './", "from '../../ring/"));
  const mutated = await import(path.href);
  for (const n of [8000, 64000]) await assert.rejects(allocationLaw(n, mutated), /ring-owned steady allocations/);
});
