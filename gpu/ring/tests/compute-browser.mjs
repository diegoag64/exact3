import { assertBunVersion } from '../../../game/web/bun-pin.mjs';
assertBunVersion();
import assert from 'node:assert/strict';
const { chromium } = await import('../../../tools/browser/launch.mjs');
import { serve } from '../../../game/web/build.mjs';
import { Steps } from '../../../game/web/tests/steps.mjs';

const steps = new Steps('');
const server = serve(0, process.cwd(), async path => {
  if (path === '/') return new Response('<!doctype html><canvas width="4" height="4"></canvas>', { headers: { 'Content-Type': 'text/html' } });
  if (path.endsWith('.mjs') || path.endsWith('.js')) return new Response(Bun.file(`.${path}`), { headers: { 'Content-Type': 'text/javascript' } });
});

try {
  const selected = chromium({ needs: ['gpu'] });
  assert(!selected.unavailable, selected.unavailable);
  const browser = await steps.launch(selected.executable, 'compute');
  const page = await browser.newPage();
  await page.goto(`http://127.0.0.1:${server.port}`);

  const report = await steps.group('ring.compute.browser', () => page.evaluate(async () => {
    const { RingDevice, webGpuDeviceDescriptor } = await import('/gpu/ring/ring.mjs');
    const { encodeFrame } = await import('/gpu/ring/tests/frame-codec.mjs');
    const { decodeReplies } = await import('/gpu/web/shared/replies.mjs');

    const show = v => JSON.stringify(v, (_, x) => (typeof x === 'bigint' ? `${x}n` : x));
    const check = (ok, message) => { if (!ok) throw Error(typeof message === 'function' ? message() : message); };
    const h = (index, generation = 1) => ({ index, generation });
    const utf8 = text => new TextEncoder().encode(text);
    const drain = async device => {
      const replies = [];
      for (let i = 0; i < 600; i++) {
        replies.push(...decodeReplies(device.poll()));
        if (!device.pending()) return replies;
        await new Promise(requestAnimationFrame);
      }
      throw Error('submission did not drain');
    };

    check(navigator.gpu, 'navigator.gpu is unavailable in Chromium');
    const adapter = await navigator.gpu.requestAdapter();
    check(adapter, 'WebGPU adapter is unavailable');

    const optional = [
      'shader-f16',
      'texture-compression-astc',
      'texture-compression-bc',
      'texture-compression-etc2',
      'timestamp-query',
    ];
    const descriptor = webGpuDeviceDescriptor(adapter, optional);
    const expectedFeatures = optional.filter(name => adapter.features.has(name));
    check(
      JSON.stringify(descriptor?.requiredFeatures ?? []) === JSON.stringify(expectedFeatures),
      `webGpuDeviceDescriptor mismatch: got ${JSON.stringify(descriptor)}, expected ${JSON.stringify(expectedFeatures)}`,
    );

    const raw = await adapter.requestDevice(descriptor);
    const device = new RingDevice(raw);
    let passTimes = [];
    let readbackWords = [];
    let capabilities = 0;

    try {
      capabilities = device.capabilities();
      const expectedCaps =
        (raw.features.has('shader-f16') ? 16 : 0) |
        (raw.features.has('texture-compression-astc') ? 32 : 0) |
        (raw.features.has('texture-compression-bc') ? 64 : 0) |
        (raw.features.has('texture-compression-etc2') ? 128 : 0) |
        (raw.features.has('timestamp-query') ? 256 : 0);
      check(capabilities === expectedCaps, `capabilities mismatch: got ${capabilities}, expected ${expectedCaps}`);

      const writeShader = utf8(`
@group(0) @binding(0) var dst_mip: texture_storage_2d<rgba8unorm, write>;
@compute @workgroup_size(1, 1, 1)
fn write_mip(@builtin(global_invocation_id) gid: vec3<u32>) {
  if (gid.x == 1u && gid.y == 2u) {
    textureStore(dst_mip, vec2<i32>(1, 2), vec4<f32>(0.25, 0.5, 0.75, 1.0));
  }
}
`);
      const accumShader = utf8(`
@group(0) @binding(0) var<storage, read_write> out_words: array<u32>;
@group(0) @binding(1) var src_mip: texture_2d<f32>;
@group(0) @binding(2) var src_uint: texture_2d<u32>;
@compute @workgroup_size(4, 1, 1)
fn accumulate(@builtin(global_invocation_id) gid: vec3<u32>) {
  let i = gid.x;
  if (i < 4u) {
    let c = textureLoad(src_mip, vec2<i32>(1, 2), 0);
    let u = textureLoad(src_uint, vec2<i32>(i32(i), 0), 0).x;
    let ch = select(select(select(c.x, c.y, i == 1u), c.z, i == 2u), c.w, i == 3u);
    let byte_val = u32(round(ch * 255.0));
    out_words[i] = out_words[i] + byte_val + u + (i + 1u);
  }
}
`);
      const writeEntry = utf8('write_mip');
      const accumEntry = utf8('accumulate');
      const zeroWords = new Uint8Array(16);
      const indirectBytes = new Uint8Array(12);
      const iv = new DataView(indirectBytes.buffer);
      iv.setUint32(0, 1, true);
      iv.setUint32(4, 1, true);
      iv.setUint32(8, 1, true);
      const uintTex = new Uint8Array(16 * 4);
      const uv = new DataView(uintTex.buffer);
      uv.setUint32(0, 10, true);
      uv.setUint32(4, 20, true);
      uv.setUint32(8, 30, true);
      uv.setUint32(12, 40, true);

      const chunks = [writeShader, accumShader, writeEntry, accumEntry, zeroWords, indirectBytes, uintTex];
      const offsets = [];
      let total = 0;
      for (const chunk of chunks) {
        offsets.push({ offset: total, length: chunk.length });
        total += chunk.length;
      }
      const arena = new Uint8Array(total);
      chunks.forEach((chunk, i) => arena.set(chunk, offsets[i].offset));
      const [oWriteShader, oAccumShader, oWriteEntry, oAccumEntry, oZero, oIndirect, oUintTex] = offsets;

      const frame = encodeFrame({
        commands: [
          // Render target for a real timed render pass alongside compute passes
          { name: 'CreateTexture', handle: h(1), desc: { size: { width: 4, height: 4 }, format: { tag: 0, name: 'Rgba8Unorm' }, usage: 8, samples: { tag: 1, name: 'One' }, layers: 0 } },
          { name: 'CreateTextureView', handle: h(2), texture: h(1) },
          // StorageReadWrite + COPY_SRC + COPY_DST output buffer (16 B = 4 u32 words)
          { name: 'CreateBuffer', handle: h(3), desc: { size: 16n, usage: 1 | 2 | 32 } },
          { name: 'WriteBuffer', buffer: h(3), offset: 0n, bytes: oZero },
          // Indirect dispatch args buffer (COPY_DST | INDIRECT)
          { name: 'CreateBuffer', handle: h(4), desc: { size: 16n, usage: 2 | 64 } },
          { name: 'WriteBuffer', buffer: h(4), offset: 0n, bytes: oIndirect },
          // 3-mip 8x8 Rgba8Unorm texture with TEXTURE_BINDING | STORAGE_BINDING
          { name: 'CreateMipTexture', handle: h(5), desc: { size: { width: 8, height: 8 }, format: { tag: 0, name: 'Rgba8Unorm' }, usage: 4 | 32, samples: { tag: 1, name: 'One' }, layers: 0 }, levels: 3 },
          // Mip 1 (4x4) views for storage write and texture load
          { name: 'CreateTextureViewMip', handle: h(6), texture: h(5), base_mip: 1, mip_count: 1 },
          { name: 'CreateTextureViewMip', handle: h(7), texture: h(5), base_mip: 1, mip_count: 1 },
          // 4x4 R32Uint texture initialized via WriteTexture
          { name: 'CreateTexture', handle: h(8), desc: { size: { width: 4, height: 4 }, format: { tag: 8, name: 'R32Uint' }, usage: 2 | 4, samples: { tag: 1, name: 'One' }, layers: 0 } },
          { name: 'WriteTexture', texture: h(8), region: { x: 0, y: 0, width: 4, height: 4 }, layer: 0, bytes_per_row: 16, bytes: oUintTex },
          { name: 'CreateTextureView', handle: h(9), texture: h(8) },
          // Shaders, bind group layouts, bind groups, compute pipelines
          { name: 'CreateShaderModule', handle: h(10), source: oWriteShader, requires: 0 },
          { name: 'CreateShaderModule', handle: h(11), source: oAccumShader, requires: 0 },
          { name: 'CreateBindGroupLayout', handle: h(12), entries: [{ binding: 0, visibility: { name: 'Compute' }, kind: { name: 'StorageTextureWriteRgba8Unorm' } }] },
          { name: 'CreateBindGroup', handle: h(13), layout: h(12), entries: [{ binding: 0, resource: { name: 'Texture', view: h(6) } }] },
          { name: 'CreatePipelineLayout', handle: h(14), groups: [h(12)] },
          { name: 'CreateComputePipeline', handle: h(15), desc: { layout: h(14), shader: h(10), entry: oWriteEntry } },
          {
            name: 'CreateBindGroupLayout',
            handle: h(16),
            entries: [
              { binding: 0, visibility: { name: 'Compute' }, kind: { name: 'StorageReadWrite' } },
              { binding: 1, visibility: { name: 'Compute' }, kind: { name: 'TextureUnfilterable' } },
              { binding: 2, visibility: { name: 'Compute' }, kind: { name: 'TextureUint' } },
            ],
          },
          {
            name: 'CreateBindGroup',
            handle: h(17),
            layout: h(16),
            entries: [
              { binding: 0, resource: { name: 'Buffer', handle: h(3), offset: 0n, size: 16n } },
              { binding: 1, resource: { name: 'Texture', view: h(7) } },
              { binding: 2, resource: { name: 'Texture', view: h(9) } },
            ],
          },
          { name: 'CreatePipelineLayout', handle: h(18), groups: [h(16)] },
          { name: 'CreateComputePipeline', handle: h(19), desc: { layout: h(18), shader: h(11), entry: oAccumEntry } },
          // Pass 1: Render clear
          { name: 'BeginRenderPass', desc: { pass: 1, colors: [{ view: h(2), resolve: null, load: { tag: 1, name: 'Clear', value: [0, 0, 0, 0] }, store: { tag: 0, name: 'Store' } }], depth: null, reads: [] } },
          { name: 'EndRenderPass' },
          // Pass 2: Compute write into mip 1 storage texture
          { name: 'BeginComputePass', desc: { reads: [], writes: [h(6)], pass: 2 } },
          { name: 'SetComputePipeline', handle: h(15) },
          { name: 'SetComputeBindGroup', index: 0, handle: h(13) },
          { name: 'DispatchWorkgroups', x: 4, y: 4, z: 1 },
          { name: 'EndComputePass' },
          // Pass 3: Direct compute dispatch reading mip 1 + R32Uint and accumulating into out_words
          { name: 'BeginComputePass', desc: { reads: [h(7), h(9)], writes: [], pass: 3 } },
          { name: 'SetComputePipeline', handle: h(19) },
          { name: 'SetComputeBindGroup', index: 0, handle: h(17) },
          { name: 'DispatchWorkgroups', x: 1, y: 1, z: 1 },
          { name: 'EndComputePass' },
          // Pass 4: Indirect compute dispatch accumulating a second time into out_words
          { name: 'BeginComputePass', desc: { reads: [h(7), h(9)], writes: [], pass: 4 } },
          { name: 'SetComputePipeline', handle: h(19) },
          { name: 'SetComputeBindGroup', index: 0, handle: h(17) },
          { name: 'DispatchWorkgroupsIndirect', buffer: h(4), offset: 0n },
          { name: 'EndComputePass' },
          // Read back the 4 computed u32 words
          { name: 'ReadBuffer', buffer: h(3), offset: 0n, size: 16n, into: 42n },
          // Destroy mip view via TextureView kind
          { name: 'Destroy', kind: { name: 'TextureView' }, handle: h(6) },
        ],
        bytes: arena,
      });

      device.submit_bytes(1n, frame);
      const replies = await drain(device);
      const bad = replies.find(r => r.body.name === 'Refused' || r.body.name === 'Fault');
      check(!bad, () => `unexpected failure: ${show(bad)}`);
      check(replies.some(r => r.body.name === 'Committed' && r.submission === 1n), 'expected Committed');

      const rb = replies.find(r => r.body.name === 'BufferReadback' && r.body.id === 42n);
      check(rb, 'expected BufferReadback id=42');
      check(rb.body.bytes.length === 16, `expected 16 readback bytes, got ${rb.body.bytes.length}`);
      const dv = new DataView(rb.body.bytes.buffer, rb.body.bytes.byteOffset, 16);
      readbackWords = [dv.getUint32(0, true), dv.getUint32(4, true), dv.getUint32(8, true), dv.getUint32(12, true)];
      check(
        JSON.stringify(readbackWords) === JSON.stringify([150, 300, 448, 598]),
        `compute readback mismatch: got ${JSON.stringify(readbackWords)}, expected [150, 300, 448, 598]`,
      );

      passTimes = replies
        .filter(r => r.body.name === 'PassTime')
        .map(r => ({ pass: r.body.pass, nanos: r.body.nanos === null ? null : r.body.nanos.toString() }));
      if (raw.features.has('timestamp-query')) {
        for (const id of [1, 2, 3, 4]) {
          const pt = replies.find(r => r.body.name === 'PassTime' && r.body.pass === id);
          check(pt && typeof pt.body.nanos === 'bigint' && pt.body.nanos >= 0n, () => `expected numeric PassTime for pass ${id}, got ${show(pt)}`);
        }
      } else {
        const pt = replies.find(r => r.body.name === 'PassTime' && r.body.pass === 1);
        check(pt && pt.body.nanos === null, 'expected PassTime nanos=null without timestamp-query');
      }

      // Live preflight refusal: unaligned ReadBuffer must return actionable Refused and leave the device healthy.
      const badRead = encodeFrame({
        commands: [{ name: 'ReadBuffer', buffer: h(3), offset: 0n, size: 5n, into: 43n }],
        bytes: new Uint8Array(),
      });
      device.submit_bytes(2n, badRead);
      const badReplies = await drain(device);
      check(
        badReplies.length === 1 && badReplies[0].body.name === 'Refused' && badReplies[0].body.refusal.reason.includes('fix:'),
        () => `expected actionable Refused for unaligned ReadBuffer, got ${show(badReplies)}`,
      );

      // Recovery/continuity proof: a subsequent valid ReadBuffer still commits after preflight refusal.
      const followUp = encodeFrame({
        commands: [{ name: 'ReadBuffer', buffer: h(3), offset: 4n, size: 8n, into: 44n }],
        bytes: new Uint8Array(),
      });
      device.submit_bytes(3n, followUp);
      const followReplies = await drain(device);
      const rb2 = followReplies.find(r => r.body.name === 'BufferReadback' && r.body.id === 44n);
      check(rb2 && followReplies.some(r => r.body.name === 'Committed'), 'valid follow-up after refusal must commit');
      const dv2 = new DataView(rb2.body.bytes.buffer, rb2.body.bytes.byteOffset, 8);
      check(dv2.getUint32(0, true) === 300 && dv2.getUint32(4, true) === 448, 'follow-up slice readback mismatch');
    } finally {
      device.free();
    }

    // Second device without timestamp-query requested: compute + ReadBuffer still work with zero timestamp queries.
    const plainAdapter = await navigator.gpu.requestAdapter();
    check(plainAdapter, 'fresh WebGPU adapter for plain device is unavailable');
    const plainRaw = await plainAdapter.requestDevice();
    let plainQuerySets = 0;
    const origCreateQuerySet = plainRaw.createQuerySet.bind(plainRaw);
    plainRaw.createQuerySet = (...args) => { plainQuerySets++; return origCreateQuerySet(...args); };
    const plainDevice = new RingDevice(plainRaw);
    try {
      check((plainDevice.capabilities() & 256) === 0, 'plain device must not report TIMESTAMP_QUERIES');
      const data = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]);
      const frame = encodeFrame({
        commands: [
          { name: 'CreateBuffer', handle: h(1), desc: { size: 8n, usage: 1 | 2 } },
          { name: 'WriteBuffer', buffer: h(1), offset: 0n, bytes: { offset: 0, length: 8 } },
          { name: 'ReadBuffer', buffer: h(1), offset: 0n, size: 8n, into: 7n },
        ],
        bytes: data,
      });
      plainDevice.submit_bytes(1n, frame);
      const replies = await drain(plainDevice);
      const rb = replies.find(r => r.body.name === 'BufferReadback' && r.body.id === 7n);
      check(rb && JSON.stringify([...rb.body.bytes]) === JSON.stringify([1, 2, 3, 4, 5, 6, 7, 8]), 'plain device ReadBuffer mismatch');
      check(plainQuerySets === 0, `plain device allocated ${plainQuerySets} query sets`);
    } finally {
      plainDevice.free();
    }

    return {
      adapter: {
        vendor: adapter.info?.vendor ?? '',
        architecture: adapter.info?.architecture ?? '',
        features: expectedFeatures,
      },
      capabilities,
      readbackWords,
      passTimes,
      plainQuerySets,
    };
  }));

  console.log(JSON.stringify({ status: 'PASS', ...report }));
} finally {
  await steps.close('compute');
  server.stop(true);
}
