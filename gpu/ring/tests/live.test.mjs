import { test, expect } from 'bun:test';
import { readFile, mkdir, writeFile } from 'node:fs/promises';
import { hash, recordedFrame } from '../ring.mjs';
import { testSource } from './access.mjs';
import { decodeFrame, encodeFrame } from './frame-codec.mjs';
import { decodeReplies } from '../../web/shared/replies.mjs';

const built = new URL('../../target/live-tests/', import.meta.url);
await mkdir(built, { recursive: true });
const source = (await readFile(new URL('../ring.mjs', import.meta.url), 'utf8')).replaceAll("from './", "from '../../ring/");
await writeFile(new URL('ring.mjs', built), testSource(source));
const { RingDevice, testAccess } = await import(new URL('ring.mjs', built).href);
async function retainedPlans(seed = false) {
  let instrumented = source;
  if (seed) {
    expect(instrumented.split('        work.previous=null;')).toHaveLength(2);
    instrumented = instrumented.replace('        work.previous=null;', '        frame.previous=work.previous;');
  }
  instrumented = 'const captures = new WeakMap(); export { captures };\n' + instrumented
    .replace('return (bytes=frame.bytes,next=id,nextWork=work)=>{', 'const replay = (bytes=frame.bytes,next=id,nextWork=work)=>{')
    .replace('};\n    }\n    for(;s.index<frame.offsets.length;', '};\n      captures.set(replay, () => ({ frame, work })); return replay;\n    }\n    for(;s.index<frame.offsets.length;');
  const name = seed ? 'retained-seed.mjs' : 'retained.mjs';
  await writeFile(new URL(name, built), testSource(instrumented));
  const module = await import(new URL(name, built).href);
  const { d, access } = device(module);
  const reachable = () => {
    const seen = new Set(), pending = [access.plan, access.previous, access.staged, access.waiting, access.available];
    let plans = 0;
    while (pending.length) {
      const value = pending.pop();
      if (!value || !['function', 'object'].includes(typeof value) || seen.has(value)) continue;
      seen.add(value);
      if (value.header && value.run) plans++;
      if (module.captures.has(value)) pending.push(module.captures.get(value)());
      if (!ArrayBuffer.isView(value)) pending.push(...Object.values(value));
    }
    return plans;
  };
  let maximum = 0;
  try {
    for (let i = 0; i < 1000; i++) {
      const replies = await submit(d, access, mark(write(4 * (i % 3 + 1)), 64));
      expect(replies.some(r => r.body.name === 'Committed')).toBe(true);
      maximum = Math.max(maximum, reachable());
    }
    return maximum;
  } finally { d.free(); }
}
const mark = (input, length) => {
  const bytes = Uint8Array.from(input), v = new DataView(bytes.buffer), end = bytes.length - 8;
  v.setUint32(4, v.getUint32(4, true) + 0x80000000, true);
  v.setBigUint64(end, hash(bytes.subarray(0, end - length)), true);
  return bytes;
};
function device(module = { RingDevice, testAccess }) {
  let writes = 0;
  const raw = { lost: new Promise(() => {}), pushErrorScope() {}, popErrorScope: async () => null,
    limits: {}, queue: { writeBuffer() { writes++; } }, destroy() {} };
  const d = new module.RingDevice(raw), access = module.testAccess(d);
  access.objects.set('Buffer', new Map([[1, { generation: 1, value: {} }]]));
  return { d, access, raw, writes: () => writes };
}
const write = length => encodeFrame({ commands: [{ name: 'WriteBuffer', buffer: { index: 1, generation: 1 }, offset: 0n, bytes: { offset: 0, length } }], bytes: new Uint8Array(64) });
async function submit(d, access, bytes, arenaLength = 64) {
  const token = Object.freeze({}); access.encoded.set(token, { bytes, arenaLength, staging: false });
  d.submit_encoded(1n, token);
  await Promise.resolve(); await Promise.resolve();
  return decodeReplies(d.poll());
}

test('every recorded corpus frame returns to identical bytes after the live mark', async () => {
  const rows = (await readFile(new URL('frame-cases.hex', import.meta.url), 'utf8')).trim().split('\n');
  for (const row of rows) {
    const bytes = Buffer.from(row, 'hex').subarray(4), length = decodeFrame(bytes, true).bytes.length;
    expect(Buffer.from(recordedFrame(mark(bytes, length), length))).toEqual(bytes);
  }
  expect(rows.length).toBeGreaterThan(500);
});
test('live hostile lengths tags and headers refuse before an upload', async () => {
  const good = mark(write(64), 64);
  const bad = [];
  for (let end = 0; end < good.length; end++) bad.push(good.subarray(0, end));
  for (const at of [4, 8, 16, 28, good.length - 8]) { const b = good.slice(); b[at] ^= 1; bad.push(b); }
  // Structurally valid headers still cannot make a byte range exceed the arena.
  bad.push(mark(write(65), 64));
  for (const bytes of bad) {
    const { d, access, writes } = device(), replies = await submit(d, access, bytes);
    expect(replies.some(r => ['Refused', 'Fault'].includes(r.body.name))).toBe(true);
    expect(writes()).toBe(0); d.free();
  }
  const { d, access, writes } = device();
  const changed = good.slice(); changed[changed.length - 9] ^= 1;
  expect((await submit(d, access, changed)).some(r => r.body.name === 'Committed')).toBe(true);
  expect(writes()).toBe(1); d.free();
});
test('a live frame cannot enter as transferred bytes', () => {
  const { d, writes } = device(); d.submit_bytes(1n, mark(write(64), 64));
  expect(decodeReplies(d.poll()).some(r => r.body.name === 'Refused')).toBe(true);
  expect(writes()).toBe(0); d.free();
});
test('a thousand three-layout submissions retain at most two reachable plans', async () => {
  expect(await retainedPlans()).toBeLessThanOrEqual(2);
}, 60000);
test('the retained previous link seed exceeds the same two-plan bound', async () => {
  expect(await retainedPlans(true)).toBeGreaterThan(2);
}, 60000);
test('the unchecked payload length seed is refused by the upload acceptance', async () => {
  const { d, access, writes } = device();
  access.arena = (frame, range) => frame.bytes.subarray(range.offset, range.offset + range.length);
  const replies = await submit(d, access, mark(write(65), 64));
  const accepted = replies.some(r => ['Refused', 'Fault'].includes(r.body.name)) && writes() === 0;
  expect(accepted).toBe(false); d.free();
});
