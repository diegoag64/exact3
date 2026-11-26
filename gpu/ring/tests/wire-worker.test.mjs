import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { serve } from '../../web/shared/worker.mjs';
import { RingDevice, encodeReplies } from '../ring.mjs';
import { encodeFrame } from './frame-codec.mjs';

const turns = async () => { for (let i = 0; i < 32; i++) await Promise.resolve(); };
const empty = encodeFrame({ commands: [], bytes: new Uint8Array() });
async function worker(session) {
  const messages = [], callbacks = new Map();
  let next = 0;
  const host = {
    postMessage: data => messages.push(data),
    requestAnimationFrame: f => { callbacks.set(++next, f); return next; },
    cancelAnimationFrame: id => callbacks.delete(id), close() {},
  };
  serve(async () => session, host);
  host.onmessage({ data: { type: 'start' } });
  await turns();
  assert(messages.some(m => m.ready));
  return {
    messages, callbacks,
    frame(id) { host.onmessage({ data: { type: 'frame', id, frame: empty.buffer } }); },
    async poll() {
      for (const [id, callback] of [...callbacks]) { callbacks.delete(id); callback(); }
      await turns();
    },
    stop() { host.onmessage({ data: { type: 'stop' } }); },
  };
}

// These assertions record open worker findings until its owning lane repairs admission.
test('open worker finding: a duplicate terminal consumes the original identity', async () => {
  const session = new RingDevice({ lost: new Promise(() => {}), adapterInfo: {},
    pushErrorScope() {}, popErrorScope: async () => null, destroy() {}, limits: {} });
  const w = await worker(session);
  try {
    w.frame(7n); w.frame(7n); await turns(); await w.poll();
    const terminals = w.messages.flatMap(m => m.terminals ?? []);
    assert.deepEqual(terminals.map(t => [t.id, t.terminal]), [[7n, 'refused'], [7n, 'committed']]);
    assert.throws(() => assert.equal(terminals.filter(t => t.id === 7n).length, 1), /2 !== 1/);
  } finally { w.stop(); await turns(); session.free(); }
});

test('open worker finding: wasm u64 conversion strands both out-of-range identities', async () => {
  // An i64 identity export exercises the same JavaScript-to-wasm argument conversion.
  const binary = Uint8Array.from([0,97,115,109,1,0,0,0,1,6,1,96,1,126,1,126,3,2,1,0,7,6,1,2,105,100,0,0,10,6,1,4,0,32,0,11]);
  const { id: wasmId } = new WebAssembly.Instance(new WebAssembly.Module(binary)).exports;
  for (const id of [-1n, 1n << 64n]) {
    let replies = [];
    const session = {
      adapter: () => ({}), generation: () => 1, lost: () => new Promise(() => {}), pending: () => false,
      submit(submission) { replies.push({ submission: BigInt.asUintN(64, wasmId(submission)), generation: 1, body: { name: 'Committed' } }); },
      poll() { const out = encodeReplies(replies); replies = []; return out; },
    };
    const w = await worker(session);
    try {
      w.frame(id); await turns();
      for (let i = 0; i < 8; i++) await w.poll();
      assert.equal(w.messages.flatMap(m => m.terminals ?? []).length, 0);
      assert.equal(w.callbacks.size, 1, 'unmatched identity continues scheduling after the device rests');
      assert.throws(() => assert.equal(w.callbacks.size, 0), /1 !== 0/);
    } finally { w.stop(); await turns(); }
  }
});
