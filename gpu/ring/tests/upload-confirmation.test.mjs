import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { fixture, live, implementation } from './upload-fixture.mjs';
import { encodeFrame } from './frame-codec.mjs';

async function confirmation(large, invalid, api) {
  const s = await fixture(api);
  const size = large ? 1048576 : 320000, offset = large ? 4194304 : 0;
  try {
    s.raw.delayStagingScopes = true;
    s.raw.stagingError = 'out-of-memory';
    s.raw.invalidStaging = invalid;
    const destination = await s.create(large ? 10 * 1024 * 1024 : size);
    const write = async byte => {
      s.submit(live(size, byte, [], BigInt(offset)));
      await s.settle();
      assert(destination.bytes.every((value, at) => value === (at >= offset && at < offset + size ? byte : 0)), 'destination bytes equal the frame');
    };
    await write(17);
    assert.equal(s.counts().writes, 1, 'unconfirmed staging writes direct');
    assert.equal(s.counts().copies, 0, 'unconfirmed staging is never a copy source');
    assert.equal(s.scopes.length, 3, 'all private creation scopes are pending');
    const pool = s.access.uploads.get(destination);
    s.raw.delayStagingScopes = false;
    s.device.submit_bytes(2n, encodeFrame({ commands: [{ name: 'CreateBuffer',
      handle: { index: 2, generation: 1 }, desc: { size: 320000n, usage: 2 } }], bytes: new Uint8Array() }));
    await s.settle(); await s.settle();
    const other = s.access.objects.get('Buffer').get(2).value;
    const otherPool = s.access.uploads.get(other);
    for (let i = 0; i < 2; i++) {
      s.scopes.shift()(); await s.microtasks();
      await write(18 + i);
      assert.equal(s.counts().writes, i + 2, 'every creation scope must confirm before staging');
    }
    s.scopes.shift()(); await s.settle();
    if (invalid) {
      assert(!destination.dead, 'destination survives optional allocation failure');
      assert.equal(s.access.uploads.has(destination), false, 'failed destination pool is gone');
      assert.equal(s.access.uploadBytes, 3 * other.size, 'only failed pool accounting is released');
      assert(pool.every(({ buffer }) => buffer.dead && buffer.mapState === 'unmapped'), 'failed pool leaves nothing mapped');
      assert(!other.dead && otherPool.every(slot => slot.confirmed && !slot.dead && slot.buffer.mapState === 'mapped'), 'another destination and its pool are untouched');
      await write(29);
    } else {
      await write(29);
      assert.equal(s.counts().copies, 1, 'confirmed staging becomes eligible');
      assert.equal(s.counts().writes, 3, 'confirmed staging stops direct writes');
    }
  } finally {
    for (const finish of s.scopes.splice(0)) finish();
    s.device.free(); await s.deliver();
  }
}

for (const large of [false, true]) {
  for (const invalid of [1, 2]) {
    test(`delayed allocation failure ${invalid}, large=${large}, preserves the frame`, () => confirmation(large, invalid), 60000);
    test(`unconfirmed slot seed is refused for allocation ${invalid}, large=${large}`, async () => {
      const api = await implementation('unconfirmed-slot', 'confirmed:false', 'confirmed:true');
      await assert.rejects(confirmation(large, invalid, api), /invalid staging copy source|unconfirmed staging writes direct/);
      console.log(JSON.stringify({ seed: 'unconfirmed-slot', invalid, large, status: 'REFUSED' }));
    }, 60000);
  }
  test(`all creation scopes confirm before staging, large=${large}`, () => confirmation(large, 0), 60000);
}
