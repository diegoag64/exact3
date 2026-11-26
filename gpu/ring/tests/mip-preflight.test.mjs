import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { fixture, implementation, handle } from './upload-fixture.mjs';
import { encodeFrame } from './frame-codec.mjs';

globalThis.GPUTextureUsage = { COPY_SRC: 1, COPY_DST: 2, TEXTURE_BINDING: 4, RENDER_ATTACHMENT: 16 };
const guard = "if(!(d.usage&2)||d.samples.tag!==1||d.format.name==='Depth32Float')fail('texture write usage; fix: use a single sample color COPY_DST texture');";

async function acceptance(desc, api) {
  const s = await fixture(api);
  try {
    s.raw.createTexture = d => ({ desc: d, destroy() {} });
    s.raw.queue.writeTexture = () => {};
    const destination = await s.create(4);
    s.device.submit_bytes(1n, encodeFrame({ commands: [
      { name: 'CreateTexture', handle, desc },
    ], bytes: new Uint8Array() }));
    await s.settle();
    s.device.submit_bytes(2n, encodeFrame({ commands: [
      { name: 'WriteBuffer', buffer: handle, offset: 0n, bytes: { offset: 0, length: 4 } },
      { name: 'WriteTextureMip', texture: handle, region: { x: 0, y: 0, width: 1, height: 1 },
        bytes: { offset: 0, length: 4 }, bytes_per_row: 4, layer: 0, mip: 0 },
    ], bytes: new Uint8Array([7, 7, 7, 7]) }));
    await s.deliver(); await s.microtasks();
    const replies = s.replies();
    assert(destination.bytes.every(b => b === 0), 'preflight refuses before the preceding write');
    assert(replies.some(r => r.body.name === 'Fault' || r.body.name === 'Refused'), 'invalid mip write refuses');
    assert(!replies.some(r => r.body.name === 'Committed'), 'invalid mip write never commits');
  } finally { s.device.free(); await s.deliver(); }
}

for (const [name, usage, samples, format] of [
  ['missing copy destination', 4, 'One', 'Rgba8Unorm'],
  ['multisampled', 2, 'Four', 'Rgba8Unorm'],
  ['depth', 2, 'One', 'Depth32Float'],
]) {
  const desc = { size: { width: 1, height: 1 }, format: { name: format }, usage, samples: { name: samples }, layers: 0 };
  test(`mip preflight: ${name}`, () => acceptance(desc));
  test(`mip preflight seed: ${name}`, async () => {
    const api = await implementation(`mip-${samples}-${format}-${usage}`, guard, '');
    await assert.rejects(acceptance(desc, api), /preflight refuses before the preceding write/);
  });
}
