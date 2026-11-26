// Compare the ordinary page's actual encoded frames before and after model support.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';

async function frames(path) {
  const { instance } = await WebAssembly.instantiate(await Bun.file(path).arrayBuffer(), {});
  const w = instance.exports, p = w.session_new(1, 1n), out = [];
  const args = new Uint8Array(21), data = new DataView(args.buffer);
  data.setUint32(0, 64, true); data.setBigUint64(13, 1n, true);
  new Uint8Array(w.memory.buffer, w.allocate(p, args.length), args.length).set(args);
  assert.equal(w.make(p), 0); assert.equal(w.attach(p, 0, 544, 544, 1), 0);
  const frame = phase => {
    assert.equal(w.frame(p, 0, phase), 0);
    out.push(new Uint8Array(w.memory.buffer, w.output(p), w.output_len(p)).slice());
  };
  frame(1);
  for (const tick of [1n, 7n, 60n]) {
    assert.equal(w.advance(p, tick), 0);
    for (const phase of [0, 0.5, 1]) frame(phase);
  }
  assert.equal(w.resize(p, 0, 320, 240, 2), 0); frame(1);
  assert.equal(w.rebuild(p, 2), 0); frame(1);
  w.session_free(p);
  return out;
}
function equal(before, after) {
  assert.equal(after.length, before.length);
  for (let i = 0; i < before.length; i++) assert.deepEqual(after[i], before[i], `ordinary frame ${i} differs`);
}
const [base, ...pages] = process.argv.slice(2);
assert(base && pages.length, 'name the base page and each current page wasm');
const reference = await frames(base);
for (const page of pages) {
  const actual = await frames(page); equal(reference, actual);
  const changed = actual.map(b => b.slice()); changed[0][0] ^= 1;
  assert.throws(() => equal(reference, changed), /ordinary frame 0 differs/);
  console.log(JSON.stringify({ page, frames: actual.length, bytes: actual.reduce((n,b)=>n+b.length,0), digest: createHash('sha256').update(Buffer.concat(actual)).digest('hex'), seed: 'REFUSED' }));
}
