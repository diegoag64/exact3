import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { testSource } from './access.mjs';
import { decodeFrame, encodeFrame } from './frame-codec.mjs';
import { hash } from '../ring.mjs';
import { decodeReplies } from '../../web/shared/replies.mjs';

const source = await readFile(new URL('../ring.mjs', import.meta.url), 'utf8');
const built = new URL('../../target/wire-bounds/', import.meta.url);
await mkdir(built, { recursive: true });
async function implementation(seed = '', from = '', to = '') {
  if (from) assert(source.includes(from), `seed target: ${seed}`);
  const file = new URL(`${seed || 'kept'}.mjs`, built);
  await writeFile(file, testSource(from ? source.replace(from, to) : source).replaceAll("from './", "from '../../ring/"));
  return import(file.href);
}
const api = await implementation();
const rows = (await readFile(new URL('wire-bounds.hex', import.meta.url), 'utf8')).trim().split('\n').map(row => {
  const [name, expected, hex] = row.split(' ');
  return { name, expected, bytes: new Uint8Array(Buffer.from(hex, 'hex')) };
});
globalThis.GPUTextureUsage = { COPY_SRC: 1, COPY_DST: 2, TEXTURE_BINDING: 4, RENDER_ATTACHMENT: 16 };

async function fixture(implementation = api) {
  const calls = [];
  const call = name => calls.push(name);
  const raw = {
    lost: new Promise(() => {}),
    limits: { maxBufferSize: 1 << 20, maxTextureDimension2D: 4096, maxTextureArrayLayers: 256 },
    pushErrorScope() { call('scope'); }, popErrorScope() { return Promise.resolve(null); }, destroy() {},
    createBuffer({ size }) {
      call('buffer');
      return { size, mapAsync: async () => {}, getMappedRange: () => new ArrayBuffer(size), unmap() {}, destroy() {} };
    },
    createTexture() { call('texture'); return { destroy() {} }; },
    createBindGroupLayout() { call('layout'); return {}; },
    createBindGroup() { call('binding'); return {}; },
    createCommandEncoder() {
      call('encoder');
      return { copyTextureToTexture() { call('present'); }, copyTextureToBuffer() { call('readback'); }, finish() { return {}; } };
    },
    queue: { submit() { call('submit'); } },
  };
  const device = new implementation.RingDevice(raw);
  await device.attach(0, { width: 1, height: 1, getContext: () => ({ configure() {}, unconfigure() {}, getCurrentTexture: () => ({}) }) });
  return { device, calls, access: implementation.testAccess(device) };
}
async function drain(device) {
  const replies = [];
  for (let turns = 0; turns < 64; turns++) {
    await Promise.resolve();
    replies.push(...decodeReplies(device.poll()));
    if (!device.pending()) return replies;
  }
  assert.fail('submission must drain within 64 turns');
}
function submit(device, access, bytes, mode, id = 7n) {
  if (mode === 'bytes') return device.submit_bytes(id, bytes);
  bytes = bytes.slice();
  if (mode === 'live') {
    const view = new DataView(bytes.buffer);
    view.setUint32(4, view.getUint32(4, true) + 0x80000000, true);
    view.setBigUint64(bytes.length - 8, hash(bytes.subarray(0, -8)), true);
  }
  const token = Object.freeze({});
  access.encoded.set(token, { bytes, arenaLength: 0, staging: true });
  device.submit_encoded(id, token);
}
async function acceptance(row, mode, implementation = api, retained = false) {
  const { device, access, calls } = await fixture(implementation);
  try {
    let bytes = row.bytes;
    if (retained) {
      const frame = decodeFrame(bytes, true), command = frame.commands.pop();
      submit(device, access, encodeFrame(frame), mode, 6n);
      assert.equal((await drain(device)).at(-1).body.name, 'Committed');
      calls.length = 0;
      bytes = encodeFrame({ commands: command ? [command] : [], bytes: frame.bytes });
    }
    submit(device, access, bytes, mode);
    const replies = await drain(device);
    const terminal = replies.filter(r => ['Committed', 'Refused', 'Fault'].includes(r.body.name));
    assert.equal(terminal.length, 1, 'one terminal');
    assert.equal(terminal[0].submission, 7n, 'unchanged identity');
    const body = terminal[0].body;
    if (row.expected === 'accept') {
      assert.equal(body.name, 'Committed', row.name);
      if (row.name.startsWith('read')) assert.equal(replies.find(r => r.body.name === 'Readback')?.body.bytes.length, 4);
    } else {
      assert.equal(body.name, mode === 'bytes' ? 'Refused' : 'Fault', `${row.name}: invalid frame committed`);
      assert.match(body.refusal?.reason ?? body.reason, new RegExp(`${row.expected}.*fix:`));
      assert(!calls.some(name => ['binding', 'readback', 'present', 'submit'].includes(name)), 'invalid command has no effect');
      if (mode === 'bytes') assert.equal(calls.length, 0, 'external refusal precedes every GPU call');
    }
  } finally { device.free(); }
}
for (const row of rows) for (const mode of ['bytes', 'encoded', 'live']) for (const retained of [false, true]) {
  test(`wire bounds ${mode} ${retained ? 'retained' : 'created'}: ${row.name}`, () => acceptance(row, mode, api, retained));
}
for (const mode of ['bytes', 'encoded', 'live']) for (const retained of [false, true]) {
  test(`wire completed image ${mode} ${retained ? 'retained' : 'created'}: token alone repairs`, async () => {
    const frame = decodeFrame(rows.find(r => r.name === 'completed-zero').bytes, true);
    frame.commands.at(-1).target.image.producer_completion = 1n;
    await acceptance({ name: 'completed-token', expected: 'accept', bytes: encodeFrame(frame) }, mode, api, retained);
  });
}

async function identities(implementation = api) {
  for (const id of [-1n, 1n << 64n, 7, '7', null]) {
    const { device, access } = await fixture(implementation);
    try {
      for (const mode of ['bytes', 'encoded', 'live', 'foreign']) {
        assert.throws(() => mode === 'foreign' ? device.submit_encoded(id, {}) : submit(device, access, rows[0].bytes, mode, id), /identity.*fix:/);
        assert.deepEqual(await drain(device), [], 'invalid identity never wraps into a reply');
      }
    } finally { device.free(); }
  }
  for (const id of [0n, 7n, (1n << 64n) - 1n]) {
    const { device, access } = await fixture(implementation);
    try {
      for (const mode of ['bytes', 'encoded', 'live', 'foreign']) {
        if (mode === 'foreign') device.submit_encoded(id, {});
        else submit(device, access, rows[0].bytes, mode, id);
        const replies = await drain(device);
        assert.equal(replies.length, 1);
        assert.equal(replies[0].submission, id);
        assert.equal(replies[0].body.name, mode === 'foreign' ? 'Refused' : 'Committed');
      }
    } finally { device.free(); }
  }
}
test('wire identities retain both u64 limits and reject invalid identities before token refusal', () => identities());

{
  const seeds = [
    ['binding', "if(r.name==='Buffer'&&(!r.size||r.offset+r.size>entry.desc.size||(binding<2&&!(entry.desc.usage&(16<<binding)))))fail('buffer binding; fix: supply usage and a positive range');", 'Uniform-zero'],
    ['readback', "if(!(d.usage&1)||d.samples.tag!==1||d.layers!==0)fail('readback usage; fix: use a single sample COPY_SRC texture that is no array');", 'read-2'],
    ['present', "if(d.format.name==='Depth32Float'||d.samples.tag!==1||d.layers!==0)fail('present format; fix: present a single sample color texture that is no array');", 'surface-2'],
  ];
  for (const [name, guard, row] of seeds) test(`wire seed: removed ${name} guard is refused`, async () => {
    const mutated = await implementation(name, guard);
    for (const mode of ['bytes', 'encoded', 'live']) await assert.rejects(acceptance(rows.find(r => r.name === row), mode, mutated), /invalid frame committed/);
  });
  test('wire seed: token identity check is refused', async () => {
    const mutated = await implementation('identity', 'this.#live();submission(id);const encoded=', 'this.#live();const encoded=');
    await assert.rejects(identities(mutated), /Missing expected exception/);
  });
  for (const [seed, guard, names] of [
    ['binding-usage', '||(binding<2&&!(entry.desc.usage&(16<<binding)))', ['Uniform-missing-usage', 'StorageRead-missing-usage']],
    ['completion', '||!image.producer_completion', ['completed-zero']],
  ]) test(`wire seed: unchecked ${seed} is refused`, async () => {
    const mutated = await implementation(seed, guard);
    for (const name of names) for (const mode of ['bytes', 'encoded', 'live']) for (const retained of [false, true]) {
      await assert.rejects(acceptance(rows.find(r => r.name === name), mode, mutated, retained), /invalid frame committed/);
    }
  });
}
