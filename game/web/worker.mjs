import { decodeRefusal } from './refusal.mjs';
import { bindEncoder } from './ring/ring.mjs';
import { decodeReplies } from './ring/shared/replies.mjs';
import { decodeReport, encode } from './wire.mjs';
import { record } from './record.mjs';
import { input, argumentsShape, tickRate, seed } from './schema.mjs';

const cap = 4, step = 1000 / tickRate;
export function serve() {
let wasm, pointer, device, submitFrame, raw, refusals = {}, held = true, suspended = false, failed = false;
let resting = false;
let callback, last = 0, remainder = 0, inputPending = false, submission = 0n;
let chain = Promise.resolve();
const output = () => new Uint8Array(wasm.memory.buffer, wasm.output(pointer), wasm.output_len(pointer));
const refusal = raw => refusals[raw] ? `${raw}: ${refusals[raw].template}` : raw;
const message = () => {
  const length = wasm.panic_len();
  const bytes = length
    ? new Uint8Array(wasm.memory.buffer, wasm.panic_message(), length)
    : new Uint8Array(wasm.memory.buffer, wasm.message(pointer), wasm.message_len(pointer));
  return decodeRefusal(bytes, refusals) ?? refusal(new TextDecoder().decode(bytes));
};
const invoke = (name, ...args) => {
  if (failed || wasm.panicked(pointer)) throw Error(`poisoned session: ${message()}`);
  try { if (wasm[name](pointer, ...args) !== 0) throw Error(message()); }
  catch (error) { if (wasm.panicked(pointer)) throw Error(message()); throw error; }
};
const read = name => { invoke(name); return JSON.parse(new TextDecoder().decode(output())); };
const state = () => { const s = read('state'); if (s.game.x_bits !== undefined) { const b = new ArrayBuffer(4), v = new DataView(b); v.setUint32(0, s.game.x_bits, true); s.game.x = v.getFloat32(0, true); delete s.game.x_bits; } return { ...s, ...s.game, cap }; };
const put = bytes => {
  if (wasm.panicked(pointer)) throw Error(`poisoned session: ${message()}`);
  const ptr = wasm.allocate(pointer, bytes.length); if (!ptr) throw Error(message());
  new Uint8Array(wasm.memory.buffer, ptr, bytes.length).set(bytes);
};
const stopCallback = () => { if (callback !== undefined) cancelAnimationFrame(callback); callback = undefined; };
const fail = error => { if (failed) return; failed = true; stopCallback(); if (wasm?.panicked(pointer)) error = Error(`poisoned session: ${message()}`); console.error(error); postMessage(record('failure', { error: String(error) })); };
const enqueue = fn => { chain = chain.then(fn).catch(fail); };
const drain = async () => {
  while (device.pending()) {
    const replies = decodeReplies(device.poll());
    if (replies.some(r => r.body.name === 'DeviceLost')) return false;
    for (const r of replies) {
      if (['Refused', 'Fault'].includes(r.body.name)) throw Error(r.body.reason ?? r.body.refusal.reason);
    }
    if (device.pending()) await new Promise(resolve => setTimeout(resolve, 0));
  }
  return true;
};
const advance = n => { invoke('advance', BigInt(n)); };
async function draw(phase, inspect = true) {
  submitFrame(++submission, 0, phase);
  const digest = inspect ? [...new Uint8Array(await crypto.subtle.digest('SHA-256', output()))].map(b => b.toString(16).padStart(2, '0')).join('') : null;
  if (!await drain()) return;
  if (!inspect) return;
  invoke('report', 0, phase); const report = decodeReport(output()), s = state();
  return { digest, report, hash: s.hash, state: s };
}
const wants = () => { const value = wasm.wants_frame(pointer, 0); if (value > 1) throw Error('view unavailable; fix: attach the view'); return !!value; };
const schedule = () => {
  if (!held && !suspended && !failed && callback === undefined) callback = requestAnimationFrame(now => {
    callback = undefined; enqueue(() => live(now));
  });
};
async function live(now) {
  if (held || suspended || failed) return;
  if (resting) { last = now; remainder = 0; resting = false; }
  remainder += Math.min(Math.max(0, now - last), cap * step); last = now;
  const due = Math.min(cap, Math.floor(remainder / step)); remainder -= due * step;
  if (due) { advance(due); inputPending = false; }
  const changed = wants();
  if (changed) await draw(remainder / step, false);
  if (changed || wants() || inputPending) schedule(); else resting = true;
}
const wake = () => { inputPending = true; schedule(); };
function watchLoss() {
  const generation = device.generation();
  device.lost().then(() => enqueue(async () => {
    if (failed || generation !== device.generation()) return;
    stopCallback(); device.poll(); await device.recover(); invoke('rebuild', device.generation());
    if (!held) await draw(1, false); watchLoss(); wake();
  }));
}
// Test worker seam.
async function dispatch(data) {
  switch (data.type) {
    case 'start': {
      if (wasm) throw Error('session exists; fix: start a fresh worker');
      const { canvas, facts, options } = data;
      refusals = await (await fetch(new URL('./refusals.json', import.meta.url))).json();
      const request = async () => {
        if (!navigator.gpu) throw Error('WebGPU unavailable; fix: enable WebGPU in a secure browser');
        const adapter = await navigator.gpu.requestAdapter();
        if (!adapter || (adapter.info.isFallbackAdapter && !options.allowFallback)) throw Error('hardware adapter required; fix: enable hardware WebGPU or explicitly allow fallback');
        raw = await adapter.requestDevice(); return raw;
      };
      const module = await WebAssembly.compileStreaming(fetch(new URL('./fixture.wasm', import.meta.url)));
      const binding = bindEncoder(await request(), module, { request });
      ({ wasm, pointer, device, draw: submitFrame } = binding);
      const args = encode({ bodies: options.bodies ?? 64, rest: !!options.rest, panic_at: BigInt(options.panic ?? 0) }, argumentsShape);
      const bytes = new Uint8Array(args.length + 8); bytes.set(args); new DataView(bytes.buffer).setBigUint64(args.length, seed, true);
      put(bytes); invoke('make');
      canvas.width = facts.width; canvas.height = facts.height;
      await device.attach(0, canvas); invoke('attach', 0, facts.width, facts.height, facts.ratio);
      held = options.held ?? false; last = performance.now(); await draw(1, false); watchLoss(); wake(); return state();
    }
    case 'input':
      put(encode({ at: wasm.next_tick(pointer), player: 0, kind: data.kind }, input)); invoke('input'); inputPending = true; wake(); return;
    case 'advance':
      if (suspended) throw Error('session suspended; fix: resume before advancing');
      if (!held) throw Error('clock live; fix: hold it before explicit advance');
      if (!Number.isSafeInteger(data.n) || data.n < 0) throw Error('invalid tick count; fix: use a nonnegative integer');
      advance(data.n); inputPending = false; return state();
    case 'draw': return draw(data.phase);
    case 'resize': {
      const { width, height, ratio } = data.facts;
      if (width > raw.limits.maxTextureDimension2D || height > raw.limits.maxTextureDimension2D) throw Error('size exceeds device limit; fix: use a smaller surface');
      invoke('resize', 0, width, height, ratio); await device.resize(0, width, height);
      if (!held) { await draw(1, false); wake(); } return;
    }
    case 'clock':
      if (!['held', 'live'].includes(data.value)) throw Error('unknown clock; fix: choose held or live');
      stopCallback(); held = data.value === 'held'; last = performance.now(); remainder = 0; resting = false; wake(); return state();
    case 'suspend': stopCallback(); suspended = data.value; last = performance.now(); remainder = 0; resting = false; if (!suspended) wake(); return state();
    case 'state': return state();
    case 'save': invoke('save'); return [...output()];
    case 'load': put(Uint8Array.from(data.bytes)); invoke('load'); inputPending = false; wake(); return state();
    case 'barrier': return;
    case 'stop': stopCallback(); device.free(); wasm.session_free(pointer); return;
    // Test message seam.
    default: throw Error('unknown message; fix: use the host control surface');
  }
}
onmessage = ({ data }) => enqueue(async () => {
  try { data = record(data.type, data); postMessage(record('reply', { id: data.id, result: await dispatch(data), error: '' })); }
  catch (error) {
    if (wasm?.panicked(pointer)) error = Error(`poisoned session: ${message()}`);
    postMessage(record('reply', { id: data.id, result: undefined, error: String(error) }));
    if (wasm?.panicked(pointer)) fail(error);
  }
});
}
serve();
