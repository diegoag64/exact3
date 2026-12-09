import { open } from './page.mjs';
import { WebDevice, fixture } from './check/exact_gpu_web.js';
import { testAccess } from './tests/ring-test.mjs';
import { decodeFrame, encodeFrame } from './tests/frame-codec.mjs';
import { terminal } from './encoded.mjs';
const assert = (ok, why) => { if (!ok) throw Error(why); };
export async function sessionChecks(seed='') {
  const release = await open(), allowed = ['constructor', 'encode_fixture', 'submit_encoded', 'submit_bytes', 'submit', 'generation', 'capabilities', 'adapter', 'lost', 'pending', 'settled', 'poll', 'attach', 'resize', 'detach', 'recover', 'hold', 'free'].sort();
  assert(JSON.stringify([...Reflect.ownKeys(release), ...Reflect.ownKeys(Object.getPrototypeOf(release))].sort()) === JSON.stringify(allowed), 'public session surface');
  const encoded = await release.encode_fixture(1, 15, 0);
  release.submit_encoded(1n, encoded); release.submit_encoded(2n, encoded);
  // Each formerly reachable record and helper receives foreign metadata; private work ignores it.
  const foreign = { bytes: new Uint8Array(32), arenaLength: 0, staging: false };
  for (const name of ['staged', 'waiting', 'start', 'finish', 'execute', 'encodedFrame']) {
    assert(release[name] === undefined, `${name} is private`);
    release[name] = name === 'waiting' ? [{ encoded: foreign }] : { encoded: foreign };
  }
  const r = await terminal(release, 1n);
  assert(r.some(r => r.id === 1n && r.tag === 0), 'substituted bytes never reach direct path');
  release.free();
  const results = [];
  for (const full of [false, true]) {
    const canvas = Object.assign(document.createElement('canvas'), { width: 256, height: 256 }), d = await WebDevice.make(canvas);
    const access = testAccess(d); if (access.validator) access.validator.prepare = () => null;
    if(seed==='session-pipeline'){
      const finish=access.finish;access.finish=function(work){if(work.resume)for(const c of work.frame.commands)if(c?.name==='CreateRenderPipeline')testAccess(this).reply(work.id,{name:'PipelineReady',handle:c.handle});return finish(work);};
    }
    const original = decodeFrame(fixture(1, 0, 0)), frame = structuredClone(original);
    if (!full) {
      frame.commands = frame.commands.filter(c => ['CreateTexture', 'CreateTextureView', 'BeginRenderPass', 'Draw', 'EndRenderPass'].includes(c.name)).slice(0, 5);
      frame.commands = [frame.commands.find(c => c.name === 'CreateTexture'), frame.commands.find(c => c.name === 'CreateTextureView'), frame.commands.find(c => c.name === 'BeginRenderPass'), { name: 'Draw', vertices: { start: 1, end: 0 }, instances: { start: 0, end: 1 } }, { name: 'EndRenderPass' }];
      frame.commands[0].desc.size={width:4,height:4};frame.commands[0].desc.usage=8;frame.commands[2].desc.depth=null;frame.commands[2].desc.reads = []; frame.bytes = new Uint8Array();
    } else { const draw = frame.commands.find(c => c.name === 'Draw'); draw.vertices.start = draw.vertices.end + 1; }
    const token = await d.encode_fixture(1, 0, 0); Object.assign(access.encoded.get(token), { bytes: encodeFrame(frame), arenaLength: frame.bytes.length });
    let ended = 0, destroyed = 0, writes = 0;
    const end = GPURenderPassEncoder.prototype.end, destroy = GPUTexture.prototype.destroy, write = GPUQueue.prototype.writeBuffer;
    GPURenderPassEncoder.prototype.end = function(...args) { ended++; return end.apply(this, args); };
    GPUTexture.prototype.destroy = function(...args) { destroyed++; return destroy.apply(this, args); };
    GPUQueue.prototype.writeBuffer = function(...args) { writes += args[4] ?? args[2].byteLength; return write.apply(this, args); };
    try {
      d.submit_encoded(1n, token); const failed = await terminal(d, 1n), fault = failed.find(r => r.tag === 1 && /applied/.test(r.reason));
      assert(fault && !failed.some(r => r.tag === 0 || r.tag === 3), 'deferred fault publishes neither handles nor PipelineReady');
      assert(fault.reason.includes(`applied ${writes} write bytes`), 'fault reports applied writes');
      assert(ended === 1 && destroyed > 0, `fault ends pass and destroys creations: ${full}/${ended}/${destroyed}/${fault.reason}`);
    } finally { GPURenderPassEncoder.prototype.end = end; GPUTexture.prototype.destroy = destroy; GPUQueue.prototype.writeBuffer = write; }
    d.submit_encoded(2n, await d.encode_fixture(1, 0, 0)); const repair = await terminal(d, 2n);
    assert(repair.some(r => r.tag === 0) && !repair.some(r => [1, 6].includes(r.tag)), 'deferred fault repair reuses every handle');
    results.push({ full, ended, destroyed, writes, repaired: true }); d.free();
  }
  for (const edit of ['attach', 'detach', 'resize']) {
    const c = Object.assign(document.createElement('canvas'), { width: 256, height: 256 }), d = await WebDevice.make(c);
    d.submit_encoded(1n, await d.encode_fixture(1, 0, 0));
    let refused = false;
    try { if (edit === 'attach') await d.attach(1, document.createElement('canvas')); else if (edit === 'resize') await d.resize(0, 128, 128); else d.detach(0); }
    catch (e) { refused = /surface busy; fix: poll/.test(String(e)); }
    assert(refused && c.width === 256 && c.height === 256, `staged ${edit} refused`);
    assert((await terminal(d, 1n)).some(r => r.tag === 0), 'surface refusal preserves frame'); d.free();
  }
  const recoveries=[];
  for(const mode of ['free','overlap']){
    const d=await WebDevice.make(),access=testAccess(d),request=access.request,devices=new Set([access.raw]),destroy=GPUDevice.prototype.destroy;
    GPUDevice.prototype.destroy=function(){devices.delete(this);return destroy.call(this);};
    try{
      access.raw.destroy();await d.lost();let resolve,requested=0;
      const ready=new Promise(r=>resolve=r);access.request=async()=>{requested++;const raw=await request();devices.add(raw);await ready;return raw;};
      const first=d.recover();first.catch(()=>{});
      if(mode==='free')d.free();
      else {let refused=false;try{await d.recover();}catch(e){refused=/recovery pending/.test(String(e));}assert(refused,'overlapping recovery refused');}
      resolve();let rejected=false;try{await first;}catch(e){rejected=/released|cancelled/.test(String(e));}
      assert(rejected===(mode==='free')&&requested===1,'recovery belongs to live current attempt');
      assert(devices.size===(mode==='free'?0:1),'live GPUDevice count after recovery');d.free();assert(devices.size===0,'no recovery device survives free');
      recoveries.push({mode,requests:requested,liveAfterFree:devices.size});
    }finally{GPUDevice.prototype.destroy=destroy;d.free();}
  }
  const {open:openWeb}=await import('/web/page.mjs'),transient=decodeFrame(fixture(1,0,0)).commands.find(c=>c.name==='CreateTexture');transient.desc.usage=24;
  const transientResults=[];
  for(const [name,make] of [['ring',()=>WebDevice.make()],['wasm',openWeb]]){
    const d=await make();if(name==='ring'&&testAccess(d).validator)testAccess(d).validator.prepare=()=>null;
    let usage;const create=GPUDevice.prototype.createTexture;
    GPUDevice.prototype.createTexture=function(desc){usage=desc.usage;return create.call(this,desc);};
    try{
      d.submit(1n,encodeFrame({commands:[transient],bytes:new Uint8Array()}));const replies=await terminal(d,1n);
      const supported=name==='ring'&&!!GPUTextureUsage.TRANSIENT_ATTACHMENT;
      assert(supported?replies.some(r=>r.tag===0)&&!replies.some(r=>[1,6].includes(r.tag)):replies.some(r=>r.tag===6&&/TransientAttachments/.test(r.reason)),`${name} preserves or refuses transient capability`);
      if(supported)assert(usage===(GPUTextureUsage.RENDER_ATTACHMENT|GPUTextureUsage.TRANSIENT_ATTACHMENT),'transient usage reaches real GPU');
      transientResults.push({name,supported,usage:usage??null});
    }finally{GPUDevice.prototype.createTexture=create;d.free();}
  }
  return { publicSurface: allowed, faults: results, surfaces: ['attach', 'detach', 'resize'],recoveries,transient:transientResults };
}
