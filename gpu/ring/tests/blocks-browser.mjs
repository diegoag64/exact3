import { measureBlocks, settings, workloads } from './blocks.mjs';
import { open as openRing, decodeReplies } from '../page.mjs';
import { open as openWeb } from '../web/page.mjs';
import { fixture } from '../check/exact_gpu_web.js';

const require = (ok, why) => { if (!ok) throw Error(`${why}; fix: repair the measurement before reporting it`); };
const environment = { now: () => performance.now(), mark: key => performance.mark(key), schedule: fn => setTimeout(fn, 0) };
function verify(batches, ids) {
  const replies = batches.flatMap(bytes => decodeReplies(bytes));
  require(!replies.some(r => [1, 5, 6].includes(r.body.tag)), 'submission refused or device lost');
  const commits = replies.filter(r => r.body.tag === 0).map(r => r.submission);
  require(commits.length === ids.length && commits.every((id, i) => id === ids[i]), 'ordered commits missing or duplicated');
}
async function settle(device, ids) {
  const batches = [], deadline = performance.now() + 30000;
  do {
    require(performance.now() < deadline, 'setup drain timeout');
    await new Promise(resolve => setTimeout(resolve, 0));
    batches.push(device.poll());
  } while (device.pending());
  verify(batches, ids);
}
const api = () => [
  [GPUDevice.prototype, ['createCommandEncoder', 'pushErrorScope', 'popErrorScope']],
  [GPUCommandEncoder.prototype, ['beginRenderPass', 'finish']],
  [GPURenderPassEncoder.prototype, ['setPipeline', 'setVertexBuffer', 'setBindGroup', 'draw', 'end']],
  [GPUQueue.prototype, ['submit', 'writeBuffer']],
];
function observe(run, constants) {
  const calls = [], restore = [], locals = new Map();
  const value = x => {
    if (locals.has(x)) return locals.get(x);
    if (Array.isArray(x)) return x.map(value);
    if (x === undefined) return '<undefined>';
    if (x === null || typeof x !== 'object') return x;
    if (!constants.has(x)) constants.set(x, `resource${constants.size}`);
    return constants.get(x);
  };
  for (const [prototype, names] of api()) for (const name of names) {
    const original = prototype[name];
    prototype[name] = function(...args) {
      const signature = [name, value(this), ...args.map(value)], result = original.apply(this, args);
      if (['createCommandEncoder', 'beginRenderPass', 'finish'].includes(name)) locals.set(result, name);
      calls.push({ name, args, signature, receiver:this }); return result;
    };
    restore.push(() => prototype[name] = original);
  }
  try { run(); } finally { restore.forEach(fn => fn()); }
  return calls;
}
// This loop uses the exact arguments captured from a real encoded submission.
// Capture, call comparison and mutations run before warmup, without timed wrappers.
async function floorFor(device, frame, draws) {
  const constants = new Map();
  const reference = observe(() => device.submit_encoded(0n, frame), constants);
  await settle(device, [0n]);
  const args = name => reference.find(c => c.name === name)?.args;
  const [passDescriptor] = args('beginRenderPass'), [pipeline] = args('setPipeline');
  const [[vertexSlot, vertexBuffer, offset, size], [instanceSlot, instanceBuffer, instanceOffset, instanceSize]] = reference.filter(c => c.name === 'setVertexBuffer').map(c => c.args);
  const [groupSlot, group] = args('setBindGroup'), [vertices, instances, firstVertex, firstInstance] = args('draw');
  require(instances === 1 && reference.filter(c => c.name === 'draw').length === draws, 'floor draw shape');
  require(reference.length === 2 * draws + 10, 'floor call count must be 2*draws+10');
  let pending = 0; const errors = [], raw = reference.find(c=>c.name==='pushErrorScope').receiver;
  function submit(_id, seed = '') {
    raw.pushErrorScope('validation');
    const encoder = raw.createCommandEncoder(), pass = encoder.beginRenderPass(passDescriptor);
    pass.setPipeline(pipeline); pass.setVertexBuffer(vertexSlot, vertexBuffer, offset, size);
    pass.setVertexBuffer(instanceSlot, instanceBuffer, instanceOffset, instanceSize);
    for (let i = 0; i < draws; i++) {
      if (seed === 'omit-pair' && i === 0) continue;
      pass.setBindGroup(groupSlot, group);
      pass.draw(vertices, seed === 'wrong-instance' ? 0 : instances, firstVertex, firstInstance);
    }
    if (seed === 'excess-call') pass.setBindGroup(groupSlot, group);
    pass.end(); raw.queue.submit([encoder.finish()]); pending++;
    raw.popErrorScope().then(error => { if (error) errors.push(error.message); pending--; }, error => { errors.push(String(error)); pending--; });
  }
  const signature = calls => JSON.stringify(calls.map(c => c.signature));
  function compare(seed = '') {
    const actual = observe(() => submit(0n, seed), constants);
    require(signature(actual) === signature(reference), `${seed || 'floor'} WebGPU call sequence or arguments differ (${actual.length}/${reference.length})`);
  }
  compare();
  const refusals = [];
  for (const seed of ['omit-pair', 'wrong-instance', 'excess-call']) {
    try { compare(seed); } catch (error) { require(error.message.includes('WebGPU call sequence'), 'floor mutation failed outside comparison'); refusals.push({ seed, reason: error.message }); }
  }
  require(refusals.length === 3, 'floor mutation accepted');
  while (pending) await new Promise(resolve => setTimeout(resolve, 0));
  require(!errors.length, `floor validation ${errors.join('; ')}`);
  return { submit, poll: () => null, pending: () => pending > 0, verify: () => require(!errors.length, `floor validation ${errors.join('; ')}`), evidence: { calls: reference.length, draws, instances, refusals } };
}
export async function comparison(config = settings) {
  const ring = await openRing(), web = await openWeb(), adapters = [ring.adapter(), web.adapter()];
  require(adapters.every(a => a.isFallbackAdapter === false), 'hardware adapter required');
  const result = { adapters, settings: config, blocks: [], floors: {}, calls: {}, timerResolutionUs: Infinity };
  let previous = performance.now();
  for (let i = 0; i < 100000; i++) { const now = performance.now(); if (now > previous) result.timerResolutionUs = Math.min(result.timerResolutionUs, (now - previous) * 1000); previous = now; }
  ring.submit_encoded(1n, await ring.encode_fixture(1, 15, 0)); await settle(ring, [1n]);
  web.submit(1n, fixture(1, 15, 0)); await settle(web, [1n]);
  try {
    for (const [name, kind, draws] of workloads) {
      const encoded = await ring.encode_fixture(1, kind, draws), bytes = fixture(1, kind, draws);
      const implementations = {
        ring: { submit: id => ring.submit_encoded(id, encoded), poll: () => ring.poll(), pending: () => ring.pending(), verify },
        web: { submit: id => web.submit(id, bytes), poll: () => web.poll(), pending: () => web.pending(), verify },
      };
      const counts={};
      for(const [name,device] of [['ring',ring],['web',web]]) {
        const calls=observe(()=>implementations[name].submit(0n),new Map());await settle(device,[0n]);
        counts[name]={total:calls.length,methods:Object.fromEntries([...new Set(calls.map(c=>c.name))].map(method=>[method,calls.filter(c=>c.name===method).length]))};
      }
      const check=values=>require(values.ring.total===(name==='steady'?19:2*draws+10)&&values.web.total===(name==='steady'?21:2*draws+10),'paired WebGPU call counts');
      check(counts);let refused=false;
      try{check({...counts,web:{...counts.web,total:counts.web.total-1}});}catch{refused=true;}
      require(refused,'omitted web call must fail comparison');result.calls[name]={...counts,omissionRefused:refused};
      if (draws >= 2000) { implementations.floor = await floorFor(ring, encoded, draws); result.floors[name] = implementations.floor.evidence; }
      result.blocks.push(...await measureBlocks(implementations, name, environment, config));
    }
  } finally { ring.free(); web.free(); }
  return result;
}
// A known CPU payload proves the trace measures deferred work, not the wait for it.
export function deferredProbe() {
  let queued = false;
  const implementation = {
    submit() { if (!queued) { queued = true; queueMicrotask(() => { const end = performance.now() + 5; while (performance.now() < end) {} }); } },
    poll() { const end = performance.now() + 2; while (performance.now() < end) {} return null; },
    pending: () => false, verify() { queued = false; },
  };
  return measureBlocks({ ring: implementation, web: implementation }, 'probe', environment, { warmup: 0, blocks: 1, frames: 50 });
}
