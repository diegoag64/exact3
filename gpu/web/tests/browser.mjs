import { open } from './page.mjs';
import { decodeReplies } from './replies.mjs';
import { loadReplyCorpus } from './reply-corpus.mjs';

const assert = (ok, why) => { if (!ok) throw Error(why); };
const tick = () => new Promise(requestAnimationFrame);
const devices = [];
if (globalThis.GPUAdapter) {
  const request = GPUAdapter.prototype.requestDevice;
  GPUAdapter.prototype.requestDevice = async function(...args) {
    const device = await request.apply(this, args); devices.push(device); return device;
  };
}
export function pixelCounts(bytes) {
  assert(bytes.length === 256 * 256 * 4, 'readback length');
  const counts = [0, 0, 0];
  for (let i = 0; i < bytes.length; i += 4) {
    const [r, g, b, a] = bytes.subarray(i, i + 4);
    assert(b === 0 && a === 255 && ((r === 0 && g === 0) || (r === 255 && g === 0) || (r === 0 && g === 255)), `unexpected colour ${r},${g},${b},${a}`);
    counts[r ? 1 : g ? 2 : 0]++;
  }
  return counts;
}
function picture(reply) {
  assert(reply.width === 256 && reply.height === 256 && reply.format === 0, 'readback metadata');
  const counts = pixelCounts(reply.bytes);
  assert(String(counts) === '52736,9600,3200', `readback counts ${counts}; tolerance zero`);
  // Every pixel of all 50 overlaps belongs to the near layer.
  for (let row = 0; row < 5; row++) for (let col = 0; col < 10; col++)
    for (let y = 20 + row * 48; y < 28 + row * 48; y++) for (let x = 12 + col * 24; x < 20 + col * 24; x++)
      assert(reply.bytes[(y * 256 + x) * 4 + 1] === 255, 'near layer loses overlap');
  return counts;
}
async function collect(device, predicate) {
  const all = [], end = performance.now() + 20000;
  while (performance.now() < end) {
    await tick(); all.push(...decodeReplies(device.poll()));
    assert(!all.some(r => r.tag === 1), JSON.stringify(all.filter(r => r.tag === 1), (_, v) => typeof v === 'bigint' ? String(v) : v));
    if (predicate(all)) return all;
  }
  throw Error('reply deadline');
}
const has = (id, tag) => replies => replies.some(r => r.id === BigInt(id) && r.tag === tag);
const frame = async name => new Uint8Array(await (await fetch(`./${name}.bin`)).arrayBuffer());
const canvas = () => Object.assign(document.createElement('canvas'), { width: 256, height: 256 });

async function pageRun(seed) {
  const target = document.querySelector('#page'), d = await open(target);
  const scene = await frame(seed === 'wrong-clear' ? 'wrong-clear' : 'scene');
  const start = performance.now(); d.submit(1n, scene); const firstCPU = performance.now() - start;
  const r = await collect(d, has(1, 2)), navigation = performance.now(); picture(r.find(hasOne(1, 2)));
  return { navigation, submitMs: firstCPU, adapter: d.adapter() };
}
const hasOne = (id, tag) => r => r.id === BigInt(id) && r.tag === tag;

async function workerRun(seed) {
  const worker = new Worker('./worker.mjs', { type: 'module' });
  const replies = [], times = [], metadata = {};
  let failure;
  worker.onerror = e => { failure = Error(e.message); };
  worker.onmessage = ({ data }) => {
    if (data.error) failure = Error(data.error);
    if (data.ready) Object.assign(metadata, data);
    for (const t of data.terminals ?? []) if (t.submitMs !== undefined) times.push(t.submitMs);
    if (data.replies) {
      try { replies.push(...decodeReplies(seed === 'reply-truncated' ? new Uint8Array(data.replies).subarray(0, data.replies.byteLength - 1) : new Uint8Array(data.replies))); }
      catch (e) { failure = e; }
    }
  };
  const wait = async predicate => {
    const end = performance.now() + 20000;
    while (!predicate()) { if (failure) throw failure; assert(performance.now() < end, 'worker deadline'); await tick(); }
    if (failure) throw failure;
  };
  try {
    const target = document.querySelector('#worker').transferControlToOffscreen();
    worker.postMessage({ canvas: target }, [target]); await wait(() => metadata.ready);
    const bytes = await frame(seed === 'worker-clear' ? 'wrong-clear' : 'scene');
    worker.postMessage({ id: 1n, frame: bytes.buffer }, [bytes.buffer]); assert(bytes.byteLength === 0, 'frame buffer was not transferred');
    await wait(() => has(1, 2)(replies));
    const navigation = performance.now(); picture(replies.find(hasOne(1, 2)));
    await tick(); await tick();
    return { navigation, submitMs: times[0], adapter: metadata.adapter };
  } finally { worker.terminate(); }
}

async function checkedRun(seed) {
  const { default: initCheck, WebDevice: CheckedDevice, fixture } = await import('./check/exact_gpu_web.js');
  await initCheck();
  const replyWire = await loadReplyCorpus(), cases = decodeReplies(replyWire);
  const { checkCorpus } = await import('./replies.mjs'); checkCorpus(replyWire);
  let d = await CheckedDevice.make(canvas());
  const adapters = [d.adapter()];
  const native = await frame('scene'), generated = fixture(1, seed === 'replay' ? 5 : 0, 0);
  assert(native.length === generated.length && native.every((v, i) => v === generated[i]), 'native and wasm recordings differ');
  d.submit(1n, native);
  const early = decodeReplies(d.poll());
  assert(!early.some(r => r.tag === 0), 'resource creation must stage across browser turns');
  if (seed === 'out-of-order') d.seedQueueOrder();
  const order = [2, 3];
  for (const id of order) d.submit(BigInt(id), fixture(1, id === 2 ? 6 : 7, 0));
  const queued = await collect(d, has(3, 2));
  assert(String(queued.filter(r => r.tag === 0).map(r => r.id)) === '1,2,3', 'queued commits out of order');
  picture(queued.find(hasOne(1, 2)));
  assert(String(pixelCounts(queued.find(hasOne(2, 2)).bytes)) === '65536,0,0', 'queued write was not applied second');
  picture(queued.find(hasOne(3, 2)));
  d.submit(4n, fixture(1, 2, 0)); await collect(d, has(4, 0));
  const work = [];
  if (seed === 'whole-buffer') d.seedExcessUpload(true);
  for (const k of [64, 65536]) {
    const before = d.uploaded(), bytes = fixture(1, 3, k), start = performance.now();
    d.submit(BigInt(k), bytes); await collect(d, has(k, 0));
    const written = Number(d.uploaded() - before);
    assert(written === k, `work bound: k=${k}, written=${written}; bound=k`); work.push({ k, written, ms: performance.now() - start });
  }
  const raw = devices.at(-1); raw.destroy(); await raw.lost;
  if (seed === 'lost-write') d.seedLossGuard();
  // No poll between the settled lost promise and this write; the backend must guard its unwrap.
  d.submit(80n, fixture(1, 3, 64));
  const lost = await collect(d, has(0, 5));
  assert(lost.some(r => r.id === 80n && r.tag === 6 && /device lost/.test(r.reason)), 'write after loss must be refused before poll');
  await d.recover(); adapters.push(d.adapter());
  d.submit(79n, fixture(2, 2, 0)); await collect(d, has(79, 0));
  if (seed === 'stale-handle') d.seedStaleHandle();
  d.submit(81n, fixture(1, 3, 64));
  const stale = await collect(d, r => r.some(x => x.id === 81n));
  assert(stale.some(r => r.tag === 6 && /stale generation/.test(r.reason)), 'old handle accepted or not refused by name');
  d.submit(82n, fixture(2, 0, 0)); picture((await collect(d, has(82, 2))).find(hasOne(82, 2)));
  return { work, adapters };
}
window.measure = mode => mode === 'page' ? pageRun('') : workerRun('');
window.pixelCounts = pixelCounts;
window.runChecks = async seed => {
  const page = await pageRun(seed), worker = await workerRun(seed), checked = await checkedRun(seed);
  return { adapter: page.adapter, page, worker, work: checked.work, adapters: checked.adapters, checks: ['1 page readback and overlaps', '2 worker readback and presentation', '3 native recording equals wasm', '4 reply wire and queue order', '5 loss, write guard, recovery and stale handles', '7 upload work'] };
};
