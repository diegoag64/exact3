import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { parseAst } from 'rolldown/parseAst';
import { RingDevice, webGpuDeviceDescriptor } from '../ring.mjs';
import { encodeFrame } from './frame-codec.mjs';
import { decodeReplies } from '../../web/shared/replies.mjs';
import { bundleJs, stripRingFixture, withoutTimestamps } from '../../../game/web/build.mjs';

globalThis.GPUTextureUsage ??= { COPY_SRC: 1, COPY_DST: 2, TEXTURE_BINDING: 4, RENDER_ATTACHMENT: 16 };

const deferred = () => { let resolve, reject; const promise = new Promise((a, b) => { resolve = a; reject = b; }); return { promise, resolve, reject }; };
const handle = (index, generation = 1) => ({ index, generation });

function mockGpu(featureNames = [], { delayMap = false, ticksByPass = null } = {}) {
  const features = new Set(featureNames);
  let lose; const lost = new Promise(r => lose = r);
  const querySets = [], buffers = [], passDescs = [], order = [], maps = [];
  let destroyed = false;
  const raw = {
    features,
    adapterInfo: { vendor: 'test', architecture: 'test', device: 'test', description: 'test', isFallbackAdapter: false },
    limits: { maxBufferSize: 1 << 28, maxTextureDimension2D: 8192, maxTextureArrayLayers: 256 },
    lost,
    pushErrorScope() {},
    popErrorScope: () => Promise.resolve(null),
    createTexture() { return { createView() { return {}; }, destroy() {} }; },
    createQuerySet(desc) {
      const qs = { desc, destroyed: false, destroy() { this.destroyed = true; } };
      querySets.push(qs);
      return qs;
    },
    createBuffer(desc) {
      const data = new ArrayBuffer(desc.size);
      const buf = {
        desc, size: desc.size, data, mapped: false, unmappedCount: 0, destroyed: false,
        mapAsync(mode) {
          assert.equal(mode, 1, 'staging buffer maps for READ');
          order.push('mapAsync');
          if (delayMap) {
            const d = deferred();
            maps.push({ buf, resolve: () => { buf.mapped = true; d.resolve(); }, reject: e => d.reject(e) });
            return d.promise;
          }
          buf.mapped = true;
          return Promise.resolve();
        },
        getMappedRange(offset = 0, size = data.byteLength - offset) {
          assert(buf.mapped, 'getMappedRange requires mapped buffer');
          return data.slice(offset, offset + size);
        },
        unmap() { buf.mapped = false; buf.unmappedCount++; },
        destroy() { this.destroyed = true; },
      };
      buffers.push(buf);
      return buf;
    },
    createCommandEncoder() {
      const recorded = [];
      let submitted = false;
      return {
        beginRenderPass(desc) {
          passDescs.push(structuredClone({ timestampWrites: desc.timestampWrites ? {
            beginningOfPassWriteIndex: desc.timestampWrites.beginningOfPassWriteIndex,
            endOfPassWriteIndex: desc.timestampWrites.endOfPassWriteIndex,
            hasQuerySet: !!desc.timestampWrites.querySet,
          } : undefined }));
          if (desc.timestampWrites) recorded.push(desc.timestampWrites);
          return { end() {} };
        },
        resolveQuerySet(qs, first, count, dst, dstOffset) {
          assert.equal(first, 0);
          assert.equal(dstOffset, 0);
          assert(count <= qs.desc.count, 'resolveQuerySet stays within querySet count');
          order.push('resolveQuerySet');
          const out = new BigUint64Array(dst.data, 0, count);
          for (let i = 0; i < count / 2; i++) {
            const [start, end] = ticksByPass ? ticksByPass(i) : [BigInt(1000 + i * 500), BigInt(1250 + i * 500)];
            out[i * 2] = start;
            out[i * 2 + 1] = end;
          }
        },
        copyBufferToBuffer(src, srcOffset, dst, dstOffset, size) {
          order.push('copyBufferToBuffer');
          new Uint8Array(dst.data, dstOffset, size).set(new Uint8Array(src.data, srcOffset, size));
        },
        finish() { submitted = true; order.push('finish'); return { recorded, submitted }; },
      };
    },
    queue: {
      submit(cmds) { assert(cmds.length === 1 && cmds[0].submitted); order.push('submit'); },
      onSubmittedWorkDone: () => Promise.resolve(),
    },
    destroy() { destroyed = true; lose({ reason: 'destroyed', message: 'lost' }); },
  };
  return { raw, querySets, buffers, passDescs, order, maps, isDestroyed: () => destroyed };
}

function makePassFrame(generation, passCount, createTargets = true) {
  const commands = [];
  if (createTargets) {
    commands.push(
      { name: 'CreateTexture', handle: handle(1, generation), desc: { size: { width: 4, height: 4 }, format: { tag: 0, name: 'Rgba8Unorm' }, usage: 8, samples: { tag: 1, name: 'One' }, layers: 0 } },
      { name: 'CreateTextureView', handle: handle(2, generation), texture: handle(1, generation) },
    );
  }
  for (let i = 0; i < passCount; i++) {
    commands.push(
      { name: 'BeginRenderPass', desc: { pass: i + 1, colors: [{ view: handle(2, generation), resolve: null, load: { tag: 1, name: 'Clear', value: [0, 0, 0, 0] }, store: { tag: 0, name: 'Store' } }], depth: null, reads: [] } },
      { name: 'EndRenderPass' },
    );
  }
  return encodeFrame({ commands, bytes: new Uint8Array() });
}

async function drain(device) {
  const out = [];
  for (let n = 0; n < 32 && device.pending(); n++) {
    out.push(...decodeReplies(device.poll()));
    if (device.pending()) await device.settled();
  }
  const bad = out.find(r => r.body.name === 'Refused' || r.body.name === 'Fault');
  assert(!bad, `unexpected refusal/fault: ${JSON.stringify(bad)}`);
  return out;
}

test('webGpuDeviceDescriptor intersects optional features and returns undefined when empty', () => {
  const adapter = { features: new Set(['texture-compression-bc', 'timestamp-query']) };
  assert.deepEqual(
    webGpuDeviceDescriptor(adapter, ['texture-compression-astc', 'texture-compression-bc', 'timestamp-query']),
    { requiredFeatures: ['texture-compression-bc', 'timestamp-query'] },
  );
  assert.equal(webGpuDeviceDescriptor(adapter, ['texture-compression-astc']), undefined);
  assert.equal(webGpuDeviceDescriptor({ features: new Set() }, ['timestamp-query']), undefined);
  assert.equal(webGpuDeviceDescriptor({}, ['timestamp-query']), undefined);
});

test('RingDevice.capabilities maps granted features and recover fails closed if any granted capability disappears', async () => {
  const seenCaps = [];
  const validator = {
    capabilities(bits) { seenCaps.push(bits); },
    prepare() { return null; },
    finish() {},
    reset() {},
    free() {},
  };
  let nextGpu;
  const g1 = mockGpu(['shader-f16', 'texture-compression-astc', 'texture-compression-bc', 'texture-compression-etc2', 'timestamp-query']);
  const device = new RingDevice(g1.raw, { validator, request: async () => nextGpu.raw });
  const expected = 16 | 32 | 64 | 128 | 256;
  assert.equal(device.capabilities(), expected);
  assert.deepEqual(seenCaps, [expected]);

  // Lose device and attempt recovery with missing ASTC -> must fail closed and destroy the new device.
  g1.raw.destroy();
  await device.lost();
  nextGpu = mockGpu(['shader-f16', 'texture-compression-bc', 'texture-compression-etc2', 'timestamp-query']);
  await assert.rejects(() => device.recover(), /lacks granted capabilities/);
  assert(nextGpu.isDestroyed(), 'rejected recovery device must be destroyed');
  assert.equal(device.generation(), 1);

  // Recovery with all granted capabilities succeeds and re-applies validator capabilities.
  const g3 = mockGpu(['shader-f16', 'texture-compression-astc', 'texture-compression-bc', 'texture-compression-etc2', 'timestamp-query']);
  nextGpu = g3;
  await device.recover();
  assert.equal(device.generation(), 2);
  assert.equal(device.capabilities(), expected);
  assert.deepEqual(seenCaps, [expected, expected]);
  device.free();
});

async function runTimestampCheck(seedDropNanos = false) {
  const g = mockGpu(['timestamp-query'], {
    ticksByPass: i => i === 0 ? [1000n, 1750n] : [5000n, 4900n], // pass 1 valid 750ns, pass 2 non-monotonic -> null
  });
  const device = new RingDevice(g.raw);
  try {
    device.submit_bytes(1n, makePassFrame(1, 2, true));
    const replies = await drain(device);
    const passTimes = replies
      .filter(r => r.body.name === 'PassTime')
      .map(r => ({ pass: r.body.pass, nanos: seedDropNanos ? null : r.body.nanos }));
    assert.deepEqual(passTimes, [
      { pass: 1, nanos: 750n },
      { pass: 2, nanos: null },
    ], 'PassTime emits BigInt nanosecond delta for valid passes and null for non-monotonic');
    assert.deepEqual(
      g.order,
      ['resolveQuerySet', 'copyBufferToBuffer', 'finish', 'submit', 'mapAsync'],
      'resolve and copy happen before submit, and mapAsync happens after submit',
    );
    assert.equal(g.querySets.length, 1);
    assert.equal(g.buffers.filter(b => b.desc.usage === 516).length, 1, 'resolve buffer usage QUERY_RESOLVE|COPY_SRC (516)');
    assert.equal(g.buffers.filter(b => b.desc.usage === 9).length, 1, 'staging buffer usage MAP_READ|COPY_DST (9)');
    assert.equal(g.buffers.find(b => b.desc.usage === 9).unmappedCount, 1, 'staging buffer unmapped before pool return');
  } finally {
    device.free();
  }
  assert(g.querySets.every(q => q.destroyed), 'query sets destroyed on free');
  assert(g.buffers.every(b => b.destroyed), 'timestamp buffers destroyed on free');
}

test('TimestampQueries emit BigInt PassTime.nanos, track async lifecycle, and seeded None fails', async () => {
  await runTimestampCheck(false);
  await assert.rejects(() => runTimestampCheck(true), /PassTime emits BigInt nanosecond delta/);
});

test('TimestampQueries allocate zero resources without timestamp-query and reuse slots only after unmap', async () => {
  // Without timestamp-query: zero allocations, immediate PassTime null.
  const plain = mockGpu([]);
  const plainDev = new RingDevice(plain.raw);
  plainDev.submit_bytes(1n, makePassFrame(1, 1, true));
  const plainReplies = await drain(plainDev);
  assert.deepEqual(plainReplies.filter(r => r.body.name === 'PassTime').map(r => r.body), [{ tag: 4, name: 'PassTime', pass: 1, nanos: null }]);
  assert.equal(plain.querySets.length, 0);
  assert.equal(plain.buffers.length, 0);
  plainDev.free();

  // With delayed mapAsync: second in-flight submission allocates a distinct slot rather than reusing a mapped/pending one;
  // after first unmaps, third submission reuses the freed slot.
  const g = mockGpu(['timestamp-query'], { delayMap: true });
  const d = new RingDevice(g.raw);
  d.submit_bytes(1n, makePassFrame(1, 1, true));
  // Drain staged creation scopes until first submission is executed and waiting on mapAsync.
  for (let i = 0; i < 4; i++) { decodeReplies(d.poll()); await Promise.resolve(); }
  assert.equal(g.maps.length, 1);
  assert(d.pending(), 'pending stays true while timestamp mapAsync is in flight');

  d.submit_bytes(2n, makePassFrame(1, 1, false));
  for (let i = 0; i < 4; i++) { decodeReplies(d.poll()); await Promise.resolve(); }
  assert.equal(g.maps.length, 2);
  assert.equal(g.querySets.length, 2, 'in-flight submission never reuses un-unmapped slot');

  g.maps[0].resolve();
  await d.settled();
  const r1 = decodeReplies(d.poll());
  assert(r1.some(r => r.submission === 1n && r.body.name === 'PassTime' && r.body.nanos === 250n));

  // Now slot 0 has been unmapped and returned to the pool; submission 3 must reuse it.
  d.submit_bytes(3n, makePassFrame(1, 1, false));
  for (let i = 0; i < 4; i++) { decodeReplies(d.poll()); await Promise.resolve(); }
  assert.equal(g.querySets.length, 2, 'slot reused only after unmap');

  // Device loss destroys all live timestamp resources and suppresses late mapAsync replies.
  g.raw.destroy();
  await d.lost();
  assert(g.querySets.every(q => q.destroyed), 'loss destroys all query sets');
  assert(g.buffers.every(b => b.destroyed), 'loss destroys all timestamp buffers');
  g.maps[1].resolve();
  g.maps[2].resolve();
  await Promise.resolve();
  const afterLoss = decodeReplies(d.poll());
  assert(!afterLoss.some(r => r.body.name === 'PassTime'), 'late mapAsync after loss emits no PassTime');
  d.free();
});

test('TimestampQueries cap at 2048 passes per frame and emit null beyond cap without panic', async () => {
  const g = mockGpu(['timestamp-query']);
  const d = new RingDevice(g.raw);
  d.submit_bytes(1n, makePassFrame(1, 2050, true));
  const replies = await drain(d);
  const times = replies.filter(r => r.body.name === 'PassTime');
  assert.equal(times.length, 2050);
  const timed = times.filter(r => r.body.nanos !== null);
  const untimed = times.filter(r => r.body.nanos === null);
  assert.equal(timed.length, 2048);
  assert.equal(untimed.length, 2);
  assert.deepEqual(untimed.map(r => r.body.pass), [2049, 2050]);
  d.free();
});

test('EXACT_GPU_TIMESTAMPS = false compiles to 0 B of timestamp machinery and matches deleted source', async () => {
  const ringRaw = stripRingFixture(await readFile('gpu/ring/ring.mjs', 'utf8'));
  const readerRaw = (await readFile('gpu/ring/command-reader.mjs', 'utf8')).replaceAll('EXACT_GPU_MIPS', 'false');
  const schemaRaw = await readFile('gpu/ring/reply-schema.mjs', 'utf8');
  const gatedRing = ringRaw.replaceAll('EXACT_GPU_TIMESTAMPS', 'false');
  const bareRing = withoutTimestamps(gatedRing);
  const common = { './command-reader.mjs': readerRaw, './reply-schema.mjs': schemaRaw };
  const shipped = await bundleJs('./ring.mjs', { ...common, './ring.mjs': gatedRing }, { minify: true });
  const without = await bundleJs('./ring.mjs', { ...common, './ring.mjs': bareRing }, { minify: true });
  assert.equal(shipped.main.code, without.main.code, 'EXACT_GPU_TIMESTAMPS=false bundles identically to deleted timestamp source');
  assert(!/timestamp-query|createQuerySet|resolveQuerySet|timestampWrites/.test(shipped.main.code), 'zero timestamp code remains when disabled');
});

test('join-delivery requestDevice observation regex preserves negotiated descriptor on bundled worker', async () => {
  const workerRaw = (await readFile('game/web/worker.mjs', 'utf8'))
    .replace('/* BRIDGE_IMPORTS */', '')
    .replace('PAGE_START', '{}')
    .replace('OMITTED_PUBLICATIONS', '[]');
  const ringRaw = stripRingFixture(await readFile('gpu/ring/ring.mjs', 'utf8')).replaceAll('EXACT_GPU_TIMESTAMPS', 'false');
  const sources = {
    './worker.mjs': `const SOUND = false, ASSETS = false, EMBED = false, BRIDGE = false, LOOKS = false;\n${workerRaw}`,
    './ring/ring.mjs': ringRaw,
    './ring/command-reader.mjs': (await readFile('gpu/ring/command-reader.mjs', 'utf8')).replaceAll('EXACT_GPU_MIPS', 'false'),
    './ring/reply-schema.mjs': await readFile('gpu/ring/reply-schema.mjs', 'utf8'),
    './ring/shared/replies.mjs': await readFile('gpu/web/shared/replies.mjs', 'utf8'),
    './refusal.mjs': await readFile('game/web/refusal.mjs', 'utf8'),
    './wire.mjs': `const BRIDGE = false;\n${await readFile('game/web/wire.mjs', 'utf8')}`,
    './record.mjs': await readFile('game/web/record.mjs', 'utf8'),
    './schema.mjs': 'export const input = {}, argumentsShape = {}, tickRate = 60, seed = 0n;',
    './protocol.mjs': 'export const messages = {};',
  };
  const bundled = (await bundleJs('./worker.mjs', sources, { minify: true })).main.code;
  const at = /await (\w+)\.requestDevice\(([^)]*)\)/g;
  const matches = [...bundled.matchAll(at)];
  assert.equal(matches.length, 1, 'bundled worker exposes exactly one requestDevice call matching join-delivery regex');
  assert(matches[0][2].trim().length > 0, 'captured descriptor argument is non-empty');
  const transformed = bundled.replace(
    at,
    (_, name, args) => `await (console.log('tune-adapter ' + JSON.stringify({ vendor: ${name}.info.vendor, architecture: ${name}.info.architecture, device: ${name}.info.device, description: ${name}.info.description })), ${name}.requestDevice(${args}))`,
  );
  parseAst(transformed);
});
