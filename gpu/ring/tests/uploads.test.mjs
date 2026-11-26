import { test, expect } from 'bun:test';
import assert from 'node:assert/strict';
import { readFile, mkdir, writeFile } from 'node:fs/promises';
import { testSource } from './access.mjs';
import { encodeFrame } from './frame-codec.mjs';
import { hash } from '../ring.mjs';
import { decodeReplies } from '../../web/shared/replies.mjs';

const built = new URL('../../target/upload-tests/', import.meta.url);
await mkdir(built, { recursive: true });
const source = await readFile(new URL('../ring.mjs', import.meta.url), 'utf8');
await writeFile(new URL('ring.mjs', built), testSource(source).replaceAll("from './", "from '../../ring/"));
const { RingDevice, testAccess } = await import(new URL('ring.mjs', built).href);
const handle = { index: 1, generation: 1 };
function live(size, byte, offset = 0n) {
  const bytes = encodeFrame({ commands: [{ name: 'WriteBuffer', buffer: handle, offset,
    bytes: { offset: 0, length: size } }], bytes: new Uint8Array(size).fill(byte) });
  const view = new DataView(bytes.buffer);
  view.setUint32(4, view.getUint32(4, true) + 0x80000000, true);
  view.setBigUint64(bytes.length - 8, hash(bytes.subarray(0, bytes.length - 8 - size)), true);
  return bytes;
}
function fixture(seed = '', api) {
  let allocations = 0, copies = 0, writes = 0, copied = 0, lost;
  const buffers = [], maps = [];
  const raw = {
    lost: new Promise(resolve => { lost = resolve; }), limits: { maxBufferSize: 1 << 28 },
    pushErrorScope() {}, popErrorScope: async () => null,
    destroy() { for (const buffer of buffers) buffer.destroy(); },
    createBuffer({ size, usage, mappedAtCreation = false }) {
      allocations++;
      const bytes = new Uint8Array(size);
      const buffer = { size, usage, bytes, mapState: mappedAtCreation ? 'mapped' : 'unmapped',
        getMappedRange() { assert.equal(buffer.mapState, 'mapped'); return bytes.buffer; },
        unmap() { buffer.mapState = 'unmapped'; },
        mapAsync() { if (seed === 'allocate-map') raw.createBuffer({ size, usage: 6 }); buffer.mapState = 'pending'; return new Promise(resolve => maps.push(() => { buffer.mapState = 'mapped'; resolve(); })); },
        destroy() { buffer.mapState = 'unmapped'; buffer.dead = true; },
      };
      buffers.push(buffer); return buffer;
    },
    queue: {
      writeBuffer(buffer, offset, data, start = 0, size = data.byteLength) {
        writes++;
        buffer.bytes.set(new Uint8Array(data.buffer ?? data, (data.byteOffset ?? 0) + start, size), offset);
      },
      submit(commands) { for (const commandsList of commands) for (const command of commandsList) command(); },
    },
    createCommandEncoder() {
      const commands = [];
      return { copyBufferToBuffer(from, start, to, offset, size) {
        copies++; copied += size;
        commands.push(() => { if (seed !== 'skip-copy') to.bytes.set(from.bytes.subarray(start, start + size), offset); });
      }, finish() { return commands; } };
    },
  };
  const Device = api?.RingDevice ?? RingDevice;
  const device = new Device(raw), access = (api?.testAccess ?? testAccess)(device);
  const settle = async () => {
    if (seed !== 'delay-map') for (const finish of maps.splice(0)) finish();
    for (let i = 0; i < 6; i++) await Promise.resolve();
    const replies = decodeReplies(device.poll());
    assert(!replies.some(r => ['Refused', 'Fault'].includes(r.body.name)), JSON.stringify(replies, (_, v) => typeof v === 'bigint' ? String(v) : v));
  };
  const submit = bytes => {
    const token = {};
    access.encoded.set(token, { bytes, arenaLength: bytes.length - 60, staging: false });
    device.submit_encoded(1n, token);
  };
  return { device, access, raw, buffers, settle, submit, lose: () => lost(),
    counts: () => ({ allocations, copies, writes, copied }) };
}
async function acceptance(n, seed = '', api) {
  const s = fixture(seed, api), size = n * 40;
  try {
    s.device.submit_bytes(0n, encodeFrame({ commands: [{ name: 'CreateBuffer', handle,
      desc: { size: BigInt(size), usage: 2 } }], bytes: new Uint8Array() }));
    await s.settle(); await s.settle();
    const target = s.access.objects.get('Buffer').get(1).value;
    for (let i = 0; i < 6; i++) { s.submit(live(size, i + 1)); await s.settle(); }
    const before = s.counts();
    for (let i = 0; i < 8; i++) {
      s.submit(live(size, i + 30)); await s.settle();
      assert(target.bytes.every(byte => byte === i + 30), 'device bytes equal this frame');
    }
    const after = s.counts();
    assert.equal(after.allocations - before.allocations, 0, 'zero steady buffer allocations');
    assert.equal(after.writes - before.writes, 0, 'zero steady fallbacks');
    assert.equal(after.copies - before.copies, 8, 'one copy per upload');
    assert.equal(after.copied - before.copied, 8 * size, 'only the declared bytes move');
    assert(after.allocations <= 4, 'three staging buffers per destination');
    s.device.hold(true);
    assert(s.buffers.every(buffer => buffer.mapState !== 'mapped'), 'held leaves nothing mapped');
    s.submit(live(size, 99)); await s.settle();
    assert(target.bytes.every(byte => byte === 99), 'held fallback still writes');
    s.device.hold(false); await s.settle();
    s.submit(live(size, 100)); await s.settle();
    assert(target.bytes.every(byte => byte === 100), 'resume writes');
    const small = s.counts();
    s.submit(live(336, 77)); await s.settle();
    assert.equal(s.counts().writes - small.writes, 1, 'small uploads stay direct with a ready slot');
    assert(target.bytes.subarray(0, 336).every(byte => byte === 77), 'small upload bytes');
    s.lose(); await Promise.resolve();
    assert(s.buffers.filter(buffer => buffer !== target).every(buffer => buffer.dead), 'loss drops staging');
  } finally { s.device.free(); }
}
test('uploads allocate zero buffers and never fall back after six frames at eightfold sizes', async () => {
  for (const n of [8000, 64000]) await acceptance(n);
});
test('omitted copies and unavailable staging are refused by the same acceptance', async () => {
  for (const seed of ['skip-copy', 'delay-map', 'allocate-map']) await expect(acceptance(8000, seed)).rejects.toThrow(seed === 'skip-copy' ? 'device bytes' : seed === 'delay-map' ? 'zero steady fallbacks' : 'zero steady buffer allocations');
});

async function exhaustion(api) {
  const s = fixture('delay-map', api), size = 320000;
  try {
    s.device.submit_bytes(0n, encodeFrame({ commands: [{ name: 'CreateBuffer', handle,
      desc: { size: BigInt(size), usage: 2 } }], bytes: new Uint8Array() }));
    await s.settle(); await s.settle();
    for (let i = 0; i < 6; i++) s.submit(live(size, 20 + i));
    const target = s.access.objects.get('Buffer').get(1).value;
    assert(target.bytes.every(byte => byte === 25), 'exhaustion never drops the latest upload');
    assert.equal(s.counts().allocations, 4, 'exhaustion never grows the pool');
    assert.equal(s.counts().writes, 3, 'three unavailable slots fall back immediately');
    s.submit(live(336, 77));
    assert.equal(s.counts().writes, 4, 'uniform writes stay direct');
    assert(target.bytes.subarray(0, 336).every(byte => byte === 77));
    s.device.hold(true);
    assert(s.buffers.every(buffer => buffer.mapState !== 'mapped'));
  } finally { s.device.free(); }
}
test('an exhausted pool writes immediately and a small upload stays direct', () => exhaustion());

async function bounded(size, api) {
  const s = fixture('', api);
  try {
    const commands = Array.from({ length: 8 }, (_, index) => ({ name: 'CreateBuffer',
      handle: { index: index + 1, generation: 1 }, desc: { size: BigInt(size), usage: 2 } }));
    s.device.submit_bytes(0n, encodeFrame({ commands, bytes: new Uint8Array() }));
    await s.settle(); await s.settle();
    const staging = s.buffers.filter(buffer => buffer.usage === 6);
    assert(staging.length <= 12, 'at most twelve staging buffers');
    assert(staging.reduce((n, buffer) => n + buffer.size, 0) <= 33554432, 'at most 32 MiB');
    const before = s.counts();
    s.submit(live(size, 1, 4n));
    await Promise.resolve(); await Promise.resolve();
    const replies = decodeReplies(s.device.poll());
    assert(replies.some(r => r.body.name === 'Fault' && r.body.reason.includes('buffer range')), 'buffer overrun is refused');
    assert.deepEqual(s.counts(), before, 'overrun has no upload effect');
  } finally { s.device.free(); }
}
test('independent destination and byte bounds refuse an overrun', async () => {
  for (const size of [320000, 2560040, 7600000]) await bounded(size);
}, 60000);

async function mutant(name, from, to) {
  assert(source.includes(from), 'mutation target exists');
  const file = new URL(`${name}.mjs`, built);
  await writeFile(file, testSource(source.replace(from, to)).replaceAll("from './", "from '../../ring/"));
  return import(file.href);
}
test('pool lifecycle, small writes and exhaustion refuse their retained mutations', async () => {
  for (const [name, from, to, reason] of [
    ['hold', 'if(held&&slot.mapped)', 'if(false)', /held leaves nothing mapped/],
    ['loss', 'this.#dropUploads();this.#objects.clear()', 'this.#objects.clear()', /loss drops staging/],
    ['small', 'bytes.length>=262144', 'bytes.length>=0', /small uploads stay direct/],
  ]) await assert.rejects(acceptance(8000, '', await mutant(name, from, to)), reason);
  await assert.rejects(exhaustion(await mutant('fallback', 'else this.#raw.queue.writeBuffer(target,offset,bytes);', 'else {}')), /exhaustion never drops/);
}, 60000);
test('each independent pool limit and the range guard refuse their retained mutations', async () => {
  for (const [name, size, from, to, reason] of [
    ['destinations', 320000, 'this.#uploads.size>=4||', '', /at most twelve/],
    ['bytes', 7600000, '||this.#uploadBytes+size*3>33554432', '', /at most 32 MiB/],
    ['range', 320000, 'if(offset%4||bytes.length%4||offset>target.size||bytes.length>target.size-offset)', 'if(false)', /buffer overrun is refused/],
  ]) await assert.rejects(bounded(size, await mutant(name, from, to)), reason);
}, 60000);
