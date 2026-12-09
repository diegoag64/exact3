import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { RingDevice, hash } from '../ring.mjs';
import { fixture, handle } from './upload-fixture.mjs';
import { encodeFrame } from './frame-codec.mjs';
import { decodeReplies } from '../../web/shared/replies.mjs';
import { bundleJs, frameComputeCommands, stripRingFixture, withoutCompute } from '../../../game/web/build.mjs';

globalThis.GPUTextureUsage = { COPY_SRC: 1, COPY_DST: 2, TEXTURE_BINDING: 4, RENDER_ATTACHMENT: 16, STORAGE_BINDING: 8 };

const show = v => JSON.stringify(v, (_, x) => (typeof x === 'bigint' ? `${x}n` : x));
const h = (index, generation = 1) => ({ index, generation });
const h2 = h(2);
const h3 = h(3);

function utf8(text) {
  return new TextEncoder().encode(text);
}

async function drain(device) {
  const out = [];
  for (let n = 0; n < 32 && device.pending(); n++) {
    out.push(...decodeReplies(device.poll()));
    if (device.pending()) await device.settled();
  }
  out.push(...decodeReplies(device.poll()));
  return out;
}

function makeComputeGpu(features = []) {
  const featureSet = new Set(features);
  let lose;
  const lost = new Promise(r => (lose = r));
  const log = [];
  const layouts = [];
  const views = [];
  const computePipelines = [];
  const buffers = [];
  const querySets = [];
  const raw = {
    features: featureSet,
    adapterInfo: { vendor: 'test', architecture: 'test', device: 'test', description: 'test', isFallbackAdapter: false },
    limits: { maxBufferSize: 1 << 24, maxTextureDimension2D: 4096, maxTextureArrayLayers: 64 },
    lost,
    pushErrorScope() {},
    popErrorScope: () => Promise.resolve(null),
    createBuffer(desc) {
      const data = new Uint8Array(desc.size);
      const buf = {
        desc,
        size: desc.size,
        data,
        mapped: false,
        unmapped: false,
        destroyed: false,
        mapAsync(mode) {
          assert.equal(mode, 1, 'readback staging maps READ');
          buf.mapped = true;
          return Promise.resolve();
        },
        getMappedRange(offset = 0, size = data.byteLength - offset) {
          assert(buf.mapped, 'buffer must be mapped before getMappedRange');
          return data.buffer.slice(offset, offset + size);
        },
        unmap() { buf.mapped = false; buf.unmapped = true; },
        destroy() { buf.destroyed = true; },
      };
      buffers.push(buf);
      return buf;
    },
    createTexture(desc) {
      const tex = {
        desc,
        destroyed: false,
        createView(viewDesc) {
          const view = { texture: tex, viewDesc, kind: 'GPUTextureView' };
          views.push(view);
          return view;
        },
        destroy() { tex.destroyed = true; },
      };
      return tex;
    },
    createShaderModule(desc) { return { code: desc.code }; },
    createBindGroupLayout(desc) { layouts.push(desc); return { desc }; },
    createBindGroup(desc) { return { desc }; },
    createPipelineLayout(desc) { return { desc }; },
    async createComputePipelineAsync(desc) {
      const p = { desc, kind: 'GPUComputePipeline' };
      computePipelines.push(p);
      return p;
    },
    createQuerySet(desc) {
      const qs = { desc, destroy() {} };
      querySets.push(qs);
      return qs;
    },
    createCommandEncoder() {
      const ops = [];
      return {
        beginComputePass(desc) {
          log.push(['beginComputePass', desc]);
          return {
            setPipeline(p) { log.push(['setPipeline', p]); },
            setBindGroup(slot, bg) { log.push(['setBindGroup', slot, bg]); },
            dispatchWorkgroups(x, y, z) {
              log.push(['dispatchWorkgroups', x, y, z]);
              // Simulate a compute kernel stamping deterministic bytes into the first storage buffer.
              const bg = log.findLast(e => e[0] === 'setBindGroup')?.[2];
              const dst = bg?.desc?.entries?.find(e => e.resource?.buffer)?.resource?.buffer;
              if (dst) {
                for (let i = 0; i < Math.min(dst.size, 16); i++) dst.data[i] = (0x40 + i) & 0xff;
              }
            },
            dispatchWorkgroupsIndirect(buf, offset) {
              log.push(['dispatchWorkgroupsIndirect', buf, offset]);
            },
            end() { log.push(['endComputePass']); },
          };
        },
        copyBufferToBuffer(src, srcOff, dst, dstOff, size) {
          log.push(['copyBufferToBuffer', srcOff, dstOff, size]);
          ops.push(() => dst.data.set(src.data.subarray(srcOff, srcOff + size), dstOff));
        },
        resolveQuerySet(qs, first, count, dst, dstOff) {
          log.push(['resolveQuerySet', first, count]);
          ops.push(() => {
            const view = new BigUint64Array(dst.data.buffer, dstOff, count);
            for (let i = 0; i < count / 2; i++) {
              view[i * 2] = BigInt(1000 + i * 100);
              view[i * 2 + 1] = BigInt(1075 + i * 100);
            }
          });
        },
        finish() { return ops; },
      };
    },
    queue: {
      writeBuffer(buf, offset, data) {
        log.push(['writeBuffer', offset, data.byteLength]);
        buf.data.set(new Uint8Array(data.buffer, data.byteOffset, data.byteLength), offset);
      },
      submit(list) {
        log.push(['submit']);
        for (const ops of list) for (const op of ops) op();
      },
      onSubmittedWorkDone: () => Promise.resolve(),
    },
    destroy() { lose?.(); },
  };
  return { raw, log, layouts, views, computePipelines, buffers, querySets };
}

test('WebGPU ring executes CreateTextureViewMip, compute pipeline, compute pass, timestamps, and ReadBuffer', async () => {
  const gpu = makeComputeGpu(['timestamp-query']);
  const device = new RingDevice(gpu.raw);
  try {
    const srcBytes = utf8('@compute @workgroup_size(4, 1, 1) fn cs_main() {}');
    const entryBytes = utf8('cs_main');
    const indirectBytes = new Uint8Array(12);
    new DataView(indirectBytes.buffer).setUint32(0, 2, true);
    new DataView(indirectBytes.buffer).setUint32(4, 1, true);
    new DataView(indirectBytes.buffer).setUint32(8, 1, true);
    const arena = new Uint8Array(srcBytes.length + entryBytes.length + indirectBytes.length);
    arena.set(srcBytes, 0);
    arena.set(entryBytes, srcBytes.length);
    arena.set(indirectBytes, srcBytes.length + entryBytes.length);

    const frame = encodeFrame({
      commands: [
        // Storage + COPY_SRC buffer
        { name: 'CreateBuffer', handle: h(1), desc: { size: 32n, usage: 1 | 2 | 32 } },
        // Indirect dispatch buffer (INDIRECT | COPY_DST)
        { name: 'CreateBuffer', handle: h(2), desc: { size: 16n, usage: 2 | 64 } },
        { name: 'WriteBuffer', buffer: h(2), offset: 0n, bytes: { offset: srcBytes.length + entryBytes.length, length: 12 } },
        // 3-mip STORAGE_BINDING | TEXTURE_BINDING texture
        { name: 'CreateMipTexture', handle: h(10), desc: { size: { width: 8, height: 8 }, format: { name: 'Rgba8Unorm' }, usage: 4 | 32, samples: { name: 'One' }, layers: 0 }, levels: 3 },
        // Mip views stored under TextureView (not TextureViewMip!)
        { name: 'CreateTextureViewMip', handle: h(11), texture: h(10), base_mip: 0, mip_count: 1 },
        { name: 'CreateTextureViewMip', handle: h(12), texture: h(10), base_mip: 1, mip_count: 1 },
        // R32Uint texture for TextureUint binding
        { name: 'CreateTexture', handle: h(13), desc: { size: { width: 4, height: 4 }, format: { name: 'R32Uint' }, usage: 4, samples: { name: 'One' }, layers: 0 } },
        { name: 'CreateTextureView', handle: h(14), texture: h(13) },
        { name: 'CreateShaderModule', handle: h(20), source: { offset: 0, length: srcBytes.length }, requires: 0 },
        {
          name: 'CreateBindGroupLayout',
          handle: h(21),
          entries: [
            { binding: 0, visibility: { name: 'Compute' }, kind: { name: 'StorageReadWrite' } },
            { binding: 1, visibility: { name: 'Compute' }, kind: { name: 'TextureUnfilterable' } },
            { binding: 2, visibility: { name: 'Compute' }, kind: { name: 'StorageTextureWriteRgba8Unorm' } },
            { binding: 3, visibility: { name: 'Compute' }, kind: { name: 'TextureUint' } },
          ],
        },
        {
          name: 'CreateBindGroup',
          handle: h(22),
          layout: h(21),
          entries: [
            { binding: 0, resource: { name: 'Buffer', handle: h(1), offset: 0n, size: 32n } },
            { binding: 1, resource: { name: 'Texture', view: h(11) } },
            { binding: 2, resource: { name: 'Texture', view: h(12) } },
            { binding: 3, resource: { name: 'Texture', view: h(14) } },
          ],
        },
        { name: 'CreatePipelineLayout', handle: h(23), groups: [h(21)] },
        { name: 'CreateComputePipeline', handle: h(24), desc: { layout: h(23), shader: h(20), entry: { offset: srcBytes.length, length: entryBytes.length } } },
        { name: 'BeginComputePass', desc: { reads: [h(11), h(14)], writes: [h(12)], pass: 7 } },
        { name: 'SetComputePipeline', handle: h(24) },
        { name: 'SetComputeBindGroup', index: 0, handle: h(22) },
        { name: 'DispatchWorkgroups', x: 2, y: 1, z: 1 },
        { name: 'DispatchWorkgroupsIndirect', buffer: h(2), offset: 0n },
        { name: 'EndComputePass' },
        { name: 'ReadBuffer', buffer: h(1), offset: 4n, size: 8n, into: 99n },
        // Destroying mip view by TextureView kind proves createKind mapped CreateTextureViewMip -> TextureView
        { name: 'Destroy', kind: { name: 'TextureView' }, handle: h(11) },
      ],
      bytes: arena,
    });

    device.submit_bytes(1n, frame);
    const replies = await drain(device);

    assert(replies.some(r => r.body.name === 'Committed'), `expected Committed: ${show(replies)}`);
    assert(!replies.some(r => r.body.name === 'PipelineReady'), 'CreateComputePipeline does not emit PipelineReady');

    // Verify visibility Compute -> GPUShaderStage.COMPUTE (4) and binding kinds
    assert.equal(gpu.layouts.length, 1);
    assert.deepEqual(gpu.layouts[0].entries, [
      { binding: 0, visibility: 4, buffer: { type: 'storage' } },
      { binding: 1, visibility: 4, texture: { sampleType: 'unfilterable-float' } },
      { binding: 2, visibility: 4, storageTexture: { access: 'write-only', format: 'rgba8unorm' } },
      { binding: 3, visibility: 4, texture: { sampleType: 'uint' } },
    ]);

    // Verify mip views forwarded baseMipLevel & mipLevelCount
    assert.deepEqual(gpu.views[0].viewDesc, { baseMipLevel: 0, mipLevelCount: 1 });
    assert.deepEqual(gpu.views[1].viewDesc, { baseMipLevel: 1, mipLevelCount: 1 });

    // Verify compute pipeline entryPoint
    assert.equal(gpu.computePipelines.length, 1);
    assert.equal(gpu.computePipelines[0].desc.compute.entryPoint, 'cs_main');

    // Verify compute pass dispatches and timestamps
    assert(gpu.log.some(e => e[0] === 'dispatchWorkgroups' && e[1] === 2 && e[2] === 1 && e[3] === 1));
    assert(gpu.log.some(e => e[0] === 'dispatchWorkgroupsIndirect' && e[2] === 0));
    const pt = replies.find(r => r.body.name === 'PassTime' && r.body.pass === 7);
    assert(pt && pt.body.nanos === 75n, `expected PassTime nanos=75n, got ${show(pt)}`);

    // Verify ReadBuffer reply and staging buffer cleanup
    const rb = replies.find(r => r.body.name === 'BufferReadback');
    assert(rb, `expected BufferReadback reply, got ${show(replies)}`);
    assert.equal(rb.body.id, 99n);
    assert.deepEqual([...rb.body.bytes], [0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x4b]);
    const readStaging = gpu.buffers.find(b => b.desc.usage === 9 && b.size === 8);
    assert(readStaging?.unmapped && readStaging?.destroyed, 'ReadBuffer staging buffer must be unmapped and destroyed');
  } finally {
    device.free();
  }
});

test('ReadBuffer is excluded from retained direct plan cache', async () => {
  const s = await fixture();
  try {
    // Create COPY_SRC | COPY_DST buffer on handle 1
    s.device.submit_bytes(0n, encodeFrame({
      commands: [{ name: 'CreateBuffer', handle, desc: { size: 16n, usage: 1 | 2 } }],
      bytes: new Uint8Array(),
    }));
    await s.settle();

    // Live direct frame with ReadBuffer must NOT populate #plan
    const data = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]);
    const bytes = encodeFrame({
      commands: [
        { name: 'WriteBuffer', buffer: handle, offset: 0n, bytes: { offset: 0, length: 8 } },
        { name: 'ReadBuffer', buffer: handle, offset: 0n, size: 8n, into: 5n },
      ],
      bytes: data,
    });
    const view = new DataView(bytes.buffer);
    view.setUint32(4, view.getUint32(4, true) + 0x80000000, true);
    view.setBigUint64(bytes.length - 8, hash(bytes.subarray(0, bytes.length - 8 - data.length)), true);
    s.submit({ bytes, arenaLength: data.length, staging: false }, 1n);
    const replies = await s.settle();
    assert(replies.some(r => r.body.name === 'BufferReadback' && r.body.id === 5n));
    assert.equal(s.access.plan, null, 'frame containing ReadBuffer must not be retained as a plan');
  } finally {
    s.device.free();
    await s.deliver();
  }
});

test('compute preflight refuses invalid mip views, ReadBuffer alignment, indirect dispatch, and pass ordering with zero mutations', async () => {
  const badCases = [
    ['zero-mip-count', [{ name: 'CreateTexture', handle: h2, desc: { size: { width: 4, height: 4 }, format: { name: 'Rgba8Unorm' }, usage: 4, samples: { name: 'One' }, layers: 0 } }, { name: 'CreateTextureViewMip', handle: h(4), texture: h2, base_mip: 0, mip_count: 0 }]],
    ['out-of-range-mip', [{ name: 'CreateTexture', handle: h2, desc: { size: { width: 4, height: 4 }, format: { name: 'Rgba8Unorm' }, usage: 4, samples: { name: 'One' }, layers: 0 } }, { name: 'CreateTextureViewMip', handle: h(4), texture: h2, base_mip: 1, mip_count: 1 }]],
    ['read-buffer-unaligned-offset', [{ name: 'CreateBuffer', handle: h2, desc: { size: 16n, usage: 1 } }, { name: 'ReadBuffer', buffer: h2, offset: 2n, size: 4n, into: 1n }]],
    ['read-buffer-missing-copy-src', [{ name: 'ReadBuffer', buffer: handle, offset: 0n, size: 4n, into: 1n }]],
    ['dispatch-outside-pass', [{ name: 'DispatchWorkgroups', x: 1, y: 1, z: 1 }]],
    ['unterminated-compute-pass', [{ name: 'BeginComputePass', desc: { reads: [], writes: [], pass: 1 } }]],
    ['nested-compute-pass', [{ name: 'BeginComputePass', desc: { reads: [], writes: [], pass: 1 } }, { name: 'BeginComputePass', desc: { reads: [], writes: [], pass: 2 } }, { name: 'EndComputePass' }]],
    ['zero-workgroup-dispatch', [{ name: 'BeginComputePass', desc: { reads: [], writes: [], pass: 1 } }, { name: 'DispatchWorkgroups', x: 0, y: 1, z: 1 }, { name: 'EndComputePass' }]],
    ['indirect-dispatch-missing-usage', [{ name: 'BeginComputePass', desc: { reads: [], writes: [], pass: 1 } }, { name: 'DispatchWorkgroupsIndirect', buffer: handle, offset: 0n }, { name: 'EndComputePass' }]],
    ['read-buffer-inside-compute-pass', [{ name: 'CreateBuffer', handle: h2, desc: { size: 16n, usage: 1 } }, { name: 'BeginComputePass', desc: { reads: [], writes: [], pass: 1 } }, { name: 'ReadBuffer', buffer: h2, offset: 0n, size: 4n, into: 1n }, { name: 'EndComputePass' }]],
    ['storage-rw-missing-usage', [{ name: 'CreateBindGroupLayout', handle: h2, entries: [{ binding: 0, visibility: { name: 'Compute' }, kind: { name: 'StorageReadWrite' } }] }, { name: 'CreateBindGroup', handle: h(4), layout: h2, entries: [{ binding: 0, resource: { name: 'Buffer', handle, offset: 0n, size: 4n } }] }]],
  ];

  for (const [label, tail] of badCases) {
    const s = await fixture();
    try {
      const dst = await s.create(16);
      await s.deliver();
      const before = s.counts();
      const prefix = [
        { name: 'CreateBuffer', handle: h3, desc: { size: 16n, usage: 2 } },
        { name: 'WriteBuffer', buffer: handle, offset: 0n, bytes: { offset: 0, length: 16 } },
      ];
      s.device.submit_bytes(2n, encodeFrame({ commands: [...prefix, ...tail], bytes: new Uint8Array(16).fill(77) }));
      await s.deliver();
      await s.microtasks();
      const replies = s.replies();
      assert(replies.some(r => r.body.name === 'Refused'), `${label}: expected Refused, got ${show(replies)}`);
      assert(dst.bytes.every(b => b === 0), `${label}: preceding write must not mutate`);
      assert.equal(s.counts().writes, before.writes, `${label}: zero writeBuffer calls`);
    } finally {
      s.device.free();
      await s.deliver();
    }
  }
});

test('EXACT_GPU_COMPUTE = false compiles to 0 B of compute machinery, matches withoutCompute byte-for-byte, and refuses compute frames', async () => {
  const ringSrc = stripRingFixture(await readFile('gpu/ring/ring.mjs', 'utf8')).replaceAll('EXACT_GPU_TIMESTAMPS', 'false');
  const readerSrc = (await readFile('gpu/ring/command-reader.mjs', 'utf8')).replaceAll('EXACT_GPU_MIPS', 'false');
  const replySrc = await readFile('gpu/ring/reply-schema.mjs', 'utf8');

  const gatedOff = {
    './ring.mjs': ringSrc,
    './command-reader.mjs': readerSrc.replaceAll('EXACT_GPU_COMPUTE', 'false'),
    './reply-schema.mjs': replySrc,
  };
  const deleted = {
    './ring.mjs': withoutCompute(ringSrc),
    './command-reader.mjs': withoutCompute(readerSrc.replaceAll('EXACT_GPU_COMPUTE', 'false'), false),
    './reply-schema.mjs': replySrc,
  };
  const gatedOn = {
    './ring.mjs': ringSrc,
    './command-reader.mjs': readerSrc.replaceAll('EXACT_GPU_COMPUTE', 'true'),
    './reply-schema.mjs': replySrc,
  };

  const offCode = (await bundleJs('./ring.mjs', gatedOff)).main.code;
  const deletedCode = (await bundleJs('./ring.mjs', deleted)).main.code;
  const onCode = (await bundleJs('./ring.mjs', gatedOn)).main.code;

  // Feature-absent equality: 0 B delta vs physically deleting compute code.
  assert.equal(offCode, deletedCode, 'EXACT_GPU_COMPUTE = false must bundle byte-for-byte identical to deleted compute source');
  for (const token of ['createComputePipelineAsync', 'beginComputePass', 'dispatchWorkgroups', 'dispatchWorkgroupsIndirect', 'CreateComputePipeline', 'CreateTextureViewMip', 'BeginComputePass', 'EndComputePass', 'ReadBuffer', 'STORAGE_BINDING', 'unfilterable-float', 'write-only']) {
    assert(!offCode.includes(token), `EXACT_GPU_COMPUTE = false retained compute symbol: ${token}`);
  }
  // Seeded check: EXACT_GPU_COMPUTE = true retains compute symbols.
  assert(onCode.includes('createComputePipelineAsync') && onCode.includes('beginComputePass') && onCode.includes('STORAGE_BINDING'));

  // Runtime refusal check on the stripped bundle.
  const outDir = new URL('../../target/compute-gate-test/', import.meta.url);
  await mkdir(outDir, { recursive: true });
  const modPath = new URL('ring-no-compute.mjs', outDir);
  await writeFile(modPath, offCode);
  const { RingDevice: StrippedRing } = await import(modPath.href);

  const gpu = makeComputeGpu([]);
  const dev = new StrippedRing(gpu.raw);
  try {
    const refusedFrames = [
      [{ name: 'BeginComputePass', desc: { reads: [], writes: [], pass: 1 } }, { name: 'EndComputePass' }],
      [{ name: 'CreateTexture', handle: h2, desc: { size: { width: 4, height: 4 }, format: { name: 'R32Float' }, usage: 32, samples: { name: 'One' }, layers: 0 } }],
      [{ name: 'CreateBindGroupLayout', handle: h2, entries: [{ binding: 0, visibility: { name: 'Compute' }, kind: { name: 'StorageRead' } }] }],
      [{ name: 'CreateBindGroupLayout', handle: h2, entries: [{ binding: 0, visibility: { name: 'Fragment' }, kind: { name: 'StorageReadWrite' } }] }],
    ];
    for (let i = 0; i < refusedFrames.length; i++) {
      dev.submit_bytes(BigInt(i + 1), encodeFrame({ commands: refusedFrames[i], bytes: new Uint8Array() }));
      const replies = await drain(dev);
      assert(replies.some(r => r.body.name === 'Refused'), `stripped bundle must refuse compute case ${i}: ${show(replies)}`);
    }
    assert.equal(gpu.log.length, 0, 'stripped bundle must execute zero GPU calls for refused compute frames');
  } finally {
    dev.free();
  }
});

test('frameComputeCommands detects linked compute symbols and stays false for non-compute games', () => {
  assert(frameComputeCommands(['<exact_game_render_core::producer::Registrar>::compute_pipeline']));
  assert(frameComputeCommands(['<exact_game_render_core::renderer::Renderer>::read_buffer']));
  assert(frameComputeCommands(['exact_game_plant_life::diagnostics::compute_histogram_pass']));
  assert(!frameComputeCommands(['<exact_game_render_core::producer::Registrar>::array', '<exact_game_render_core::renderer::Renderer>::draw']));
});
