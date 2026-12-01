import { test, expect } from 'bun:test';
import assert from 'node:assert/strict';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { testSource } from './access.mjs';
import { encodeFrame } from './frame-codec.mjs';
import { hash } from '../ring.mjs';
import { decodeReplies } from '../../web/shared/replies.mjs';

const built = new URL('../../target/presentation-tests/', import.meta.url);
await mkdir(built, { recursive: true });
async function acceptance(seed = false) {
  let source = await readFile(new URL('../ring.mjs', import.meta.url), 'utf8');
  if (seed) {
    assert(source.includes('c.presentation??='), 'presentation seed matches');
    source = source.replace('c.presentation??=', 'c.presentation=');
  }
  const file = new URL(seed ? 'seed.mjs' : 'ring.mjs', built);
  await writeFile(file, testSource(source).replaceAll("from './", "from '../../ring/"));
  const { RingDevice, testAccess } = await import(file.href);
  const handle = { index: 1, generation: 1 };
  const bytes = encodeFrame({ commands: [{ name: 'Present', target: { name: 'Surface', surface: 0, texture: handle } }], bytes: new Uint8Array() });
  const view = new DataView(bytes.buffer);
  view.setUint32(4, view.getUint32(4, true) + 0x80000000, true);
  view.setBigUint64(bytes.length - 8, hash(bytes.subarray(0, bytes.length - 8)), true);
  for (const n of [8, 64]) {
    const froms = new Set(), tos = new Set(), sizes = new Set(), submits = new Set();
    let texture = 0, copied = 0;
    const context = { getCurrentTexture() { return ++texture; } };
    const raw = { lost: new Promise(() => {}), limits: {}, destroy() {},
      pushErrorScope() {}, popErrorScope: async () => null,
      queue: { submit(commands) { submits.add(commands); } },
      createCommandEncoder() { return {
        copyTextureToTexture(from, to, size) {
          froms.add(from); tos.add(to); sizes.add(size); copied++;
          assert.equal(to.texture, texture, 'the current surface texture is used');
        }, finish() { return {}; },
      }; },
    };
    const device = new RingDevice(raw), access = testAccess(device);
    access.objects.set('Texture', new Map([[1, { generation: 1, value: {},
      desc: { size: { width: 1280, height: 720 }, format: { name: 'Rgba8Unorm' }, usage: 1, samples: { tag: 1, name: 'One' }, layers: 0 } }]]));
    access.surfaces.set(0, { context, canvas: { width: 1280, height: 720 } });
    for (let i = 0; i < n; i++) {
      const token = {};
      access.encoded.set(token, { bytes, arenaLength: 0, staging: false });
      device.submit_encoded(BigInt(i), token);
      await Promise.resolve(); await Promise.resolve();
      const replies = decodeReplies(device.poll());
      assert(replies.some(r => r.body.name === 'Committed'));
      assert.deepEqual(replies.filter(r => r.body.name === 'Presentation')
        .map(r => [r.submission, r.body.outcome.name]), [[BigInt(i), 'NotReported']]);
    }
    device.free();
    assert.equal(copied, n, 'every frame presents');
    for (const set of [froms, tos, sizes, submits]) assert.equal(set.size, 1, 'presentation and submit descriptors are retained');
  }
}
test('presentation and submission reuse their descriptors at eightfold sizes', async () => acceptance());
test('rebuilding a presentation descriptor is refused by the same bound', async () => {
  await expect(acceptance(true)).rejects.toThrow('presentation and submit descriptors are retained');
});
