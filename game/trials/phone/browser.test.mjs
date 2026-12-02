import '../../web/bun-pin.mjs';
import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { runInNewContext } from 'node:vm';
import { readPage } from './reading.mjs';
import { instrument, timerResolution } from './prelude.mjs';

test('a hidden transition while an animation callback is pending voids the page', async () => {
  const doc = new EventTarget(), status = { dataset: {} }, callbacks = [], posts = [];
  Object.assign(doc, { readyState: 'complete', hidden: false, createElement: () => status, querySelector: () => ({ getBoundingClientRect: () => ({}) }), body: { append() { }, replaceChildren() { } } });
  const window = { Worker: class { postMessage() { } }, game: Promise.resolve({ clock() { }, press() { }, release() { }, suspend() { }, close() { } }) };
  const port = { close() { }, postMessage(cmd) { this.onmessage({ data: cmd === 'start' ? true : { ticks: [], frames: [] } }); } };
  const run = runInNewContext('(' + readPage + ')(\'drift\',()=>1,null,false,1000)', {
    document: doc, window, URL, location: new URL('http://example.test/#test'), navigator: {}, performance, MessageChannel: class { port1 = port },
    requestAnimationFrame: cb => callbacks.push(cb), fetch: async path => { posts.push(path); return new Response(); }, crossOriginIsolated: true, devicePixelRatio: 1
  });
  new window.Worker('http://example.test/worker.mjs');
  await Bun.sleep(0); callbacks.shift()(100);
  await Bun.sleep(0); assert.equal(callbacks.length, 1);
  doc.hidden = true; doc.dispatchEvent(new Event('visibilitychange')); doc.hidden = false; doc.dispatchEvent(new Event('visibilitychange'));
  callbacks.shift()(60100);
  for (let n = 0; n < 4; n++) { await Bun.sleep(0); callbacks.shift()?.(60200); }
  await run;
  assert.match(status.textContent, /hidden/);
  assert(!posts.includes('/reading'));
});

test('the wrapped export preserves a refusal and measures a coarse clock and startup requests', async () => {
  const memory = { buffer: new ArrayBuffer(16) }, ticks = [], original = { memory, live: () => 17, advance: () => 0, frame: () => 0 };
  let event, stamp = 0, last;
  const Instance = class { get exports() { return original; } };
  const chosen = { info: {}, requestDevice: async () => ({}) };
  const scope = {
    WebAssembly: { Instance, compileStreaming: async () => { } }, navigator: { gpu: { requestAdapter: async () => chosen } },
    GPUQueue: class { submit() { } }, performance: { timeOrigin: 0, now: () => Math.floor((stamp += 0.25)), getEntriesByType: () => [] },
    addEventListener: (_, fn) => { event = fn; }, URL, crypto, Uint8Array, DataView
  };
  runInNewContext('(' + instrument + ')(' + timerResolution + ')', scope);
  await scope.WebAssembly.compileStreaming({ url: 'http://example.test/fixture.wasm', clone: () => ({ arrayBuffer: () => new ArrayBuffer(0) }) });
  const adapter = await scope.navigator.gpu.requestAdapter(); await adapter.requestDevice();
  const port = { postMessage: data => { last = data; } };
  event({ data: { phonePort: true }, stopImmediatePropagation() { }, ports: [port] });
  const api = new Instance().exports;
  await port.onmessage({ data: 'start' });
  assert.equal(api.live(0, 0), 17);
  for (let n = 0; n < 8; n++) { api.advance(0, 1); api.frame(); new scope.GPUQueue().submit(); }
  await port.onmessage({ data: 'stop' });
  assert.equal(last.workerResolutionMs, 1);
  for (const t of last.ticks) ticks.push(t.ms);
  assert(ticks.includes(0) && ticks.includes(1));
  assert(last.startup.adapter.end >= last.startup.adapter.start);
  assert(last.startup.device.end >= last.startup.device.start);
  assert(last.startup.firstSubmit >= last.startup.firstTick);

  const turn = new DataView(memory.buffer, 3, 9);
  original.output = () => 3;
  original.live = (_, flags) => { turn.setUint8(0, flags); turn.setUint32(5, 1, true); return 0; };
  await port.onmessage({data: 'start'});
  for (const flags of [1, 3, 1, 2, 2, 1, 1]) {
    api.live(0, flags);
    if (flags & 1) { api.frame(); new scope.GPUQueue().submit(); }
  }
  await port.onmessage({data: 'stop'});
  assert.deepEqual(Array.from(last.ticks, t => t.resting), [false, true, false, true, true, false, false]);
  assert.deepEqual(Array.from(last.frames, f => f.restAfter), [false, true, true, false, false]);
});

test('a page that starts hidden reports the stop before waiting for a frame', async () => {
  const doc = new EventTarget(), status = {dataset:{}}, posts = [];
  Object.assign(doc, {hidden:true, readyState:'complete', createElement:()=>status, body:{append(){}}});
  await runInNewContext('('+readPage+')("drift",()=>1,null)', {
    document:doc, window:{Worker:class {}}, location:new URL('http://example.test/#test'), URL,
    fetch:async path=>{posts.push(path);return new Response();}
  });
  assert.match(status.textContent,/hidden/);
  assert.deepEqual(posts,['/void']);
});

test('the visible Grey box route records every run and missed slot after a stall', async () => {
  const doc = new EventTarget(), output = {dataset: {}}, events = [];
  Object.assign(doc, {readyState: 'complete', createElement: () => output, body: {append() {}, replaceChildren() {}},
    querySelector: () => ({getBoundingClientRect: () => ({})})});
  const window = {Worker: class extends EventTarget {
    postMessage(msg) {
      if (msg.phonePort) return;
      events.push([now, msg.event[0], msg.event[1]]);
      this.dispatchEvent(new MessageEvent('message', {data: {id: msg.id}}));
    }
  }, game: Promise.resolve({clock() {}, suspend() {}, close() {}})};
  const port = {close() {}, postMessage(cmd) { this.onmessage({data: cmd === 'start' ? true :
    {ticks: [{at: 10}], frames: [{at: 20}], workerTimeOrigin: 0, startup: {}}}); }};
  let now = 0, reading;
  const times = [0, 990, 3050, ...Array.from({length: 59}, (_, i) => (i + 4) * 1000)];
  const done = runInNewContext('(' + readPage + ')("greybox",()=>1,null,false,1000)', {
    document: doc, window, URL, location: new URL('http://example.test/#test'), navigator: {}, crossOriginIsolated: true, devicePixelRatio: 1,
    performance: {timeOrigin: 0, now: () => now, getEntriesByType: () => []}, MessageChannel: class {port1 = port},
    requestAnimationFrame: cb => setImmediate(() => cb(now = times.shift())),
    fetch: async (path, init) => { if (path === '/reading') reading = JSON.parse(init.body); return new Response(); }
  });
  new window.Worker('http://example.test/worker.mjs');
  await done;
  assert.equal(output.textContent, 'reading posted');
  assert(!events.some(([time, key]) => time < 3050 && ['KeyL', 'KeyD'].includes(key)));
  assert.deepEqual(reading.routeSlots, ['run', 'missed', 'missed', ...Array(57).fill('run')]);
  assert.deepEqual(reading.intervals.slice(0, 3), [990, 2060, 950]);
});
