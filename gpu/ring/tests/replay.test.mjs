import { test, expect } from 'bun:test';
import assert from 'node:assert/strict';
import { readFile, mkdir, writeFile } from 'node:fs/promises';
import { testSource } from './access.mjs';
import { encodeFrame } from './frame-codec.mjs';
import { hash } from '../ring.mjs';
import { decodeReplies } from '../../web/shared/replies.mjs';

const built = new URL('../../target/replay-tests/', import.meta.url);
await mkdir(built, { recursive: true });
await writeFile(new URL('ring.mjs', built), testSource((await readFile(new URL('../ring.mjs', import.meta.url), 'utf8')).replaceAll("from './", "from '../../ring/")));
const { RingDevice, testAccess } = await import(new URL('ring.mjs', built).href);
const handle = { index: 1, generation: 1 };
function fixture(draws, payload) {
  const commands = [
    { name: 'WriteBuffer', buffer: handle, offset: 0n, bytes: { offset: 0, length: 4 } },
    { name: 'BeginRenderPass', desc: { colors: [{ view: handle, resolve: null, load: { name: 'Load' }, store: { name: 'Store' } }], depth: null, reads: [], pass: 2 } },
    ...Array.from({ length: draws }, () => ({ name: 'Draw', vertices: { start: 0, end: 3 }, instances: { start: 0, end: 1 } })),
    { name: 'EndRenderPass' },
  ];
  const bytes = encodeFrame({ commands, bytes: new Uint8Array([payload, 0, 0, 0]) }), view = new DataView(bytes.buffer);
  view.setUint32(4, view.getUint32(4, true) + 0x80000000, true);
  view.setBigUint64(bytes.length - 8, hash(bytes.subarray(0, bytes.length - 12)), true);
  return bytes;
}
function setup() {
  let visits = 0, draws = 0; const uploads = [];
  const raw = { lost: new Promise(() => {}), limits: {}, destroy() {}, pushErrorScope() {}, popErrorScope: async () => null,
    queue: { writeBuffer(_buffer, _offset, bytes) { uploads.push([...bytes]); }, submit() {} },
    createCommandEncoder() { return { beginRenderPass() { return { draw() { draws++; }, end() {} }; }, finish() { return {}; } }; },
  };
  const d = new RingDevice(raw), access = testAccess(d);
  for (const kind of ['Buffer', 'TextureView']) access.objects.set(kind, new Map([[1, { generation: 1, value: {} }]]));
  const visit = access.visit; access.visit = (r, s) => { visits++; return visit(r, s); };
  const submit = async (id, bytes) => {
    const token = Object.freeze({}); access.encoded.set(token, { bytes, arenaLength: 4, staging: false });
    d.submit_encoded(id, token); await Promise.resolve(); await Promise.resolve();
    return decodeReplies(d.poll());
  };
  return { d, access, submit, uploads, visits: () => visits, draws: () => draws };
}
function accepted(replies, id, visits, draws, n, payload) {
  assert(replies.some(r => r.submission === id && r.body.name === 'Committed'));
  assert(replies.every(r => r.submission === id), 'every reply carries this submission identity');
  assert(!replies.some(r => ['Refused', 'Fault'].includes(r.body.name)));
  assert.equal(visits, 0, 'an unchanged command stream is not decoded again');
  assert.equal(draws, n, 'every draw still executes');
  assert.deepEqual(payload, [9, 0, 0, 0], 'the current arena reaches the upload');
}
test('retained decoding is zero at eight and sixty-four draws while payloads change', async () => {
  for (const n of [8, 64]) {
    const s = setup(); await s.submit(1n, fixture(n, 1));
    const visits = s.visits(), draws = s.draws();
    const replies = await s.submit(2n, fixture(n, 9));
    accepted(replies, 2n, s.visits() - visits, s.draws() - draws, n, s.uploads.at(-1));
    await s.submit(3n, fixture(n + 1, 9));
    expect(s.visits()).toBeGreaterThan(visits); s.d.free();
  }
});
test('two alternating layouts retain their own draws and current payloads', async () => {
  for (const n of [8, 64]) {
    const s = setup(); await s.submit(1n, fixture(n, 1)); await s.submit(2n, fixture(n + 1, 2));
    for (const draws of [n, n + 1, n]) {
      const visited = s.visits(), before = s.draws(), replies = await s.submit(3n, fixture(draws, 9));
      accepted(replies, 3n, s.visits() - visited, s.draws() - before, draws, s.uploads.at(-1));
    }
    s.d.free();
  }
});
test('decoding retained commands again is refused by the same work bound', async () => {
  for (const n of [8, 64]) {
    const s = setup(); await s.submit(1n, fixture(n, 1)); s.access.plan = null;
    const visits = s.visits(), draws = s.draws(), replies = await s.submit(2n, fixture(n, 9));
    expect(() => accepted(replies, 2n, s.visits() - visits, s.draws() - draws, n, s.uploads.at(-1))).toThrow('not decoded again');
    s.d.free();
  }
});
test('an intervening external frame invalidates retained handle references', async () => {
  const s = setup(); await s.submit(1n, fixture(8, 1));
  s.d.submit_bytes(2n, encodeFrame({ commands: [{ name: 'Destroy', kind: { name: 'Buffer' }, handle }], bytes: new Uint8Array() }));
  await Promise.resolve(); s.d.poll(); const writes = s.uploads.length;
  const replies = await s.submit(3n, fixture(8, 9));
  expect(replies.some(r => ['Fault', 'Refused'].includes(r.body.name))).toBe(true);
  expect(s.uploads.length).toBe(writes); s.d.free();
});
test('retaining an old payload or reply identity is refused by the replay acceptance', async () => {
  for (const stale of ['payload', 'identity']) {
    const s = setup(); await s.submit(1n, fixture(8, 1));
    const run = s.access.plan.run;
    s.access.plan.run = (bytes, id, work) => run(stale === 'payload' ? Uint8Array.of(1, 0, 0, 0) : bytes, stale === 'identity' ? 1n : id, work);
    const visited = s.visits(), draws = s.draws(), replies = await s.submit(2n, fixture(8, 9));
    expect(() => accepted(replies, 2n, s.visits() - visited, s.draws() - draws, 8, s.uploads.at(-1))).toThrow(stale === 'payload' ? 'current arena' : 'submission identity');
    s.d.free();
  }
});

test('kept layouts read no fields again at eightfold draw counts', async () => {
  const { FrameReader } = await import(new URL('ring.mjs', built).href);
  const take = FrameReader.prototype.take;
  let reads = 0;
  FrameReader.prototype.take = function(n) { reads++; return take.call(this, n); };
  try {
    for (const n of [8, 64]) {
      const s = setup(); await s.submit(1n, fixture(n, 1)); reads = 0;
      await s.submit(2n, fixture(n, 9));
      assert.equal(reads, 0, 'kept layouts read no fields');
      s.access.plan = null; reads = 0;
      await s.submit(3n, fixture(n, 9));
      expect(() => assert.equal(reads, 0, 'kept layouts read no fields')).toThrow('kept layouts read no fields');
      s.d.free();
    }
  } finally { FrameReader.prototype.take = take; }
});
