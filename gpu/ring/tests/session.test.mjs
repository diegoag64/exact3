import assert from 'node:assert/strict';
import { readFile, writeFile, mkdir } from 'node:fs/promises';
import { testSource } from './access.mjs';
import { encodeFrame } from './frame-codec.mjs';
import { decodeReplies } from '../../web/shared/replies.mjs';

globalThis.GPUTextureUsage = { COPY_SRC: 1, COPY_DST: 2, TEXTURE_BINDING: 4, RENDER_ATTACHMENT: 16 };
let source = await readFile(new URL('../ring.mjs', import.meta.url), 'utf8');
const seeds = {
  privacy: ['#staged', 'staged'],
  publish: ['      if(work.resume)work.resume(work.frame.bytes,work.id,work);', '      for(const [kind,entries] of work.objects)for(const [index,entry] of entries)this.#insert(this.#objects,kind,index,entry);\n      if(work.resume)work.resume(work.frame.bytes,work.id,work);'],
  surfaces: ['if(this.#staged||this.#waiting.length)throw', 'if(false)throw'],
  recoveryFree: ['this.#live();if(this.#recovery!==attempt)', 'if(false)'],
  recoveryOverlap: ['if(this.#recovery)throw', 'if(false)throw'],
  resize: ['!Number.isInteger(width)||!Number.isInteger(height)||width<=0||height<=0', '!width||!height'],
  pending: ['||this.#replies.length', ''],
  destroy: ['entry.value?.destroy?.();entry.value=null', 'entry.value=null'],
  transient: ['globalThis.GPUTextureUsage', '{...globalThis.GPUTextureUsage,TRANSIENT_ATTACHMENT:32}'],
  transientMapping: ['usage:textureUsage(d.usage,globalThis.GPUTextureUsage)', 'usage:textureUsage(d.usage,globalThis.GPUTextureUsage)&~32', 'transient'],
  abandon: ['abandon();throw e;', 'throw e;', 'publish'],
  appliedWrites: ['work.written=(work.written??0)+bytes.length', 'work.written=0', 'publish'],
};
if (process.argv.includes('--seeds')) {
  const refusals = [];
  for (const name of Object.keys(seeds)) {
    const p = Bun.spawn(['bun', import.meta.path, '--seed', name], { stdout: 'pipe', stderr: 'pipe' });
    const [out, err, code] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text(), p.exited]);
    assert.equal(code, 1, `${name} must fail`); assert.equal(err, '', 'seed must fail an assertion');
    const check=seeds[name][2]??name,result = JSON.parse(out); assert(result.some(r => r.name === check && r.status === 'FAIL'));
    refusals.push({seed:name,...result.find(r => r.name === check)});
  }
  console.log(JSON.stringify({ refused: refusals }, null, 2)); process.exit(0);
}
const seed = process.argv.includes('--seed') ? process.argv.at(-1) : '';
if (seed) { const [from, to] = seeds[seed]; assert(source.includes(from)); source = source.replaceAll(from, to); }
// The generated modules go to the workspace's build directory: a blocking check must not
// write beneath `gpu/ring`, whose ignored files are part of what the gate hashes.
const built = new URL('../../target/ring-tests/', import.meta.url);
await mkdir(built, { recursive: true });
await writeFile(new URL('session-test.mjs', built), testSource(source).replaceAll("from './", "from '../../ring/"));
await writeFile(new URL('session-release.mjs', built), source.replaceAll("from './", "from '../../ring/"));
const { RingDevice: ReleaseDevice } = await import(new URL('session-release.mjs', built).href);
const { RingDevice, testAccess } = await import(new URL('session-test.mjs', built).href);
const deferred = () => { let resolve; const promise = new Promise(r => resolve = r); return { promise, resolve }; };
function gpu() {
  const loss = deferred(), objects = [], calls = [], state = { live: 1, ends: 0, submits: 0, writes: 0 };
  const raw = {
    lost: loss.promise, limits: { maxTextureDimension2D: 8192, maxBufferSize: 1e7 }, features: new Set(),
    destroy() { if (state.live) { state.live = 0; loss.resolve(); } },
    pushErrorScope() {}, popErrorScope: async () => null,
    createBuffer: desc => object(desc), createTexture: desc => object(desc),
    createShaderModule: desc => object(desc), createPipelineLayout: desc => object(desc), createRenderPipeline: desc => object(desc),
    createCommandEncoder() { return { beginRenderPass() { return { draw(n) { if (n < 0) throw TypeError('draw count'); }, setPipeline() {}, end() { state.ends++; } }; }, finish() { return {}; } }; },
    queue: { writeBuffer() { state.writes++; }, submit() { state.submits++; } },
  };
  function object(desc) { const o = { desc, destroyed: false, destroy() { this.destroyed = true; }, createView() { return {}; } }; objects.push(o); calls.push(desc); return o; }
  return { raw, objects, calls, state };
}
const handle = index => ({ index, generation: 1 });
const texture = { name: 'CreateTexture', handle: handle(1), desc: { size: { width: 4, height: 4 }, format: { name: 'Rgba8Unorm' }, usage: 8, samples: { name: 'One' } } };
const view = { name: 'CreateTextureView', handle: handle(2), texture: handle(1) };
const begin = { name: 'BeginRenderPass', desc: { colors: [{ view: handle(2), resolve: null, load: { name: 'Load' }, store: { name: 'Store' } }], depth: null, reads: [], pass: 1 } };
function token(d, commands, bytes = new Uint8Array()) {
  const t = Object.freeze({}); testAccess(d).encoded.set(t, { bytes: encodeFrame({ commands, bytes }), arenaLength: bytes.length, staging: commands.some(c => c.name.startsWith('Create')) }); return t;
}
async function drain(d) { const out = []; for (let i = 0; i < 30; i++) { await Promise.resolve(); out.push(...decodeReplies(d.poll())); if (!d.pending()) return out; } throw Error('drain did not rest'); }
const canvas = () => ({ width: 4, height: 4, getContext: () => ({ configure() {}, unconfigure() {} }) });
const checks = {
  async privacy() {
    const g = gpu(), d = new ReleaseDevice(g.raw);
    const allowed = ['constructor', 'encode_fixture', 'submit_encoded', 'submit_bytes', 'submit', 'generation', 'adapter', 'lost', 'pending', 'poll', 'attach', 'resize', 'detach', 'recover', 'hold', 'free'].sort();
    assert.deepEqual([...Reflect.ownKeys(d), ...Reflect.ownKeys(Object.getPrototypeOf(d))].sort(), allowed, 'session public surface');
    assert(!/testAccess|mutate_encoded/.test(source), 'release has no test access'); d.free();
  },
  async publish() {
    const g = gpu(), d = new RingDevice(g.raw);
    const commands = [texture, view, {name:'CreateBuffer',handle:handle(3),desc:{size:4n,usage:2}}, {name:'WriteBuffer',buffer:handle(3),offset:0n,bytes:{offset:0,length:4}}, begin, { name: 'Draw', vertices: { start: 1, end: 0 }, instances: { start: 0, end: 1 } }, { name: 'EndRenderPass' }];
    d.submit_encoded(1n, token(d, commands,new Uint8Array(4))); const failed = await drain(d);
    assert(failed.some(r => r.body.name === 'Fault'), 'deferred draw must fault');
    assert(failed.some(r=>r.body.reason?.includes('applied 4 write bytes and 0 command buffers')), 'fault counts applied writes');
    assert(g.objects.every(o => o.destroyed), 'fault destroys unpublished objects');
    d.submit_encoded(2n, token(d, [texture, view]));
    assert((await drain(d)).some(r => r.body.name === 'Committed'), 'repair reuses failed handles');
    assert.equal(g.state.ends, 1, 'fault ends open pass'); assert.equal(g.state.submits, 0, 'fault drops encoder'); d.free();
  },
  async surfaces() {
    for (const edit of ['attach', 'resize', 'detach']) {
      const g = gpu(), d = new RingDevice(g.raw), c = canvas(); await d.attach(0, c);
      d.submit_encoded(1n, token(d, [texture, view])); d.submit_encoded(2n, token(d, []));
      await assert.rejects(async () => edit === 'attach' ? d.attach(1, canvas()) : edit === 'resize' ? d.resize(0, 8, 8) : d.detach(0), /surface busy.*fix: poll/);
      assert.equal(c.width, 4); assert.equal(c.height, 4); await drain(d); d.free();
    }
  },
  async recoveryFree() {
    const old = gpu(), next = gpu(), request = deferred(), d = new RingDevice(old.raw, { request: () => request.promise });
    old.raw.destroy(); await d.lost(); const recovery = d.recover(); d.free(); request.resolve(next.raw);
    await assert.rejects(recovery, /released|cancelled/); assert.equal(old.state.live + next.state.live, 0, 'abandoned device destroyed');
  },
  async recoveryOverlap() {
    const old = gpu(), next = gpu(), request = deferred(); let requests = 0;
    const d = new RingDevice(old.raw, { request: () => { requests++; return request.promise; } }); old.raw.destroy(); await d.lost();
    const first = d.recover(), second = d.recover(); first.catch(() => {}); request.resolve(next.raw);
    await assert.rejects(second, /recovery.*pending/); await first;
    assert.equal(requests, 1); assert.equal(d.generation(), 2); assert.equal(next.state.live, 1); d.free(); assert.equal(next.state.live, 0);
  },
  async resize() {
    const g = gpu(), d = new RingDevice(g.raw), c = canvas(); await d.attach(0, c);
    for (const bad of [0, -1, 0.5, NaN, Infinity, 8193]) for (const [w, h] of [[bad, 8], [8, bad]]) {
      await assert.rejects(d.resize(0, w, h), /dimensions/); assert.deepEqual([c.width, c.height], [4, 4], 'invalid resize changes neither dimension');
    }
    await d.resize(0, 8, 16); assert.deepEqual([c.width, c.height], [8, 16]); d.free();
  },
  async pending() {
    const g = gpu(), d = new RingDevice(g.raw); d.submit_encoded(1n, {});
    assert(d.pending(), 'pending includes immediate refusal'); assert.equal(decodeReplies(d.poll())[0].body.name, 'Refused'); assert(!d.pending());
    d.submit_encoded(2n, token(d, [])); await Promise.resolve(); await Promise.resolve();
    assert(d.pending(), 'pending includes completed asynchronous reply'); await drain(d); d.free();
  },
  async destroy() {
    const g = gpu(), d = new RingDevice(g.raw);
    d.submit_bytes(1n, encodeFrame({ commands: [texture, { name: 'CreateBuffer', handle: handle(3), desc: { size: 4n, usage: 2 } }], bytes: new Uint8Array() })); await drain(d);
    d.submit_bytes(2n, encodeFrame({ commands: [{ name: 'Destroy', kind: { name: 'Texture' }, handle: handle(1) }, { name: 'Destroy', kind: { name: 'Buffer' }, handle: handle(3) }], bytes: new Uint8Array() })); await drain(d);
    assert(g.objects.every(o => o.destroyed), 'Destroy releases GPU allocation'); d.free();
  },
  async transient() {
    const g = gpu(), d = new RingDevice(g.raw), t = structuredClone(texture); t.desc.usage = 24;
    d.submit_bytes(1n, encodeFrame({ commands: [t], bytes: new Uint8Array() })); const replies = await drain(d);
    assert(replies.some(r => r.body.name === 'Refused' && /TransientAttachments/.test(r.body.refusal.reason)), 'unsupported transient capability refused');
    assert.equal(g.objects.length, 0); d.free();
    globalThis.GPUTextureUsage.TRANSIENT_ATTACHMENT = 32;
    try {
      const supported = gpu(), device = new RingDevice(supported.raw);
      device.submit_bytes(1n, encodeFrame({ commands: [t], bytes: new Uint8Array() }));
      assert((await drain(device)).some(r => r.body.name === 'Committed'));
      assert.equal(supported.calls[0].usage, 48, 'transient bit reaches browser'); device.free();
    } finally { delete globalThis.GPUTextureUsage.TRANSIENT_ATTACHMENT; }
  },
};
const results = [];
for (const [name, check] of Object.entries(checks)) {
  try { await check(); results.push({ name, status: 'PASS' }); }
  catch (e) { results.push({ name, status: 'FAIL', reason: e.message }); process.exitCode = 1; }
}
console.log(JSON.stringify(results, null, 2));
