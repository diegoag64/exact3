import { testAccess } from './tests/ring-test.mjs';
import { decodeFrame,encodeFrame } from './tests/frame-codec.mjs';
import { decodeReplies } from './replies.mjs';
import { WebDevice, fixture, fixtureView, default as init } from './check/exact_gpu_web.js';
const assert = (ok, why) => { if (!ok) throw Error(why); };
const tick = () => new Promise(requestAnimationFrame);
async function collect(d, id) {
  const replies = [], end = performance.now() + 10000;
  while (performance.now() < end) {
    replies.push(...decodeReplies(d.poll()));
    if (replies.some(r => r.id === id && [0,6].includes(r.tag)) && !d.pending()) return replies;
    await tick();
  }
  throw Error('extra check deadline');
}
// W10 bounds are fixed before running: bytes=k; calls<=2*n+12 for n wire commands.
export async function extra(seed = '') {
  await init();
  const d = await WebDevice.make(),adapter=d.adapter();
  const calls = [], original = GPUQueue.prototype.writeBuffer;
  GPUQueue.prototype.writeBuffer = function(...args) {
    calls.push({buffer:args[2].buffer, bytes:args[4] ?? args[2].byteLength});
    return original.apply(this,args);
  };
  try {
    if (seed === 'leak-refused') d.seedRefusedHandles();
    if (seed === 'early-upload') d.seedEarlyUpload();
    d.submit(1n, fixture(1, 10, 0));
    const refused = await collect(d, 1n);
    assert(refused.some(r => r.tag === 6) && !refused.some(r => r.tag === 0), 'bad shader must refuse');
    assert(calls.length === 0, 'refused frame uploads nothing');
    d.submit(2n, fixture(1, 11, 0));
    const repaired = await collect(d, 2n);
    assert(repaired.some(r => r.tag === 0) && !repaired.some(r => r.tag === 6), 'repair reuses uncommitted handles');
    assert(calls.reduce((n,c) => n+c.bytes,0) === 4, 'repaired frame uploads four bytes');
    d.free();
    const modes = [];
    for (const [kind, expected] of [[12,[255,0,0,255]],[13,[255,0,0,255]],[14,[0,0,255,255]]]) {
      const s = await WebDevice.make();
      if (seed === ({12:'indexed-strip',13:'resolve',14:'depth-only'})[kind]) s.seedRenderMode(seed);
      s.submit(1n, fixture(1,kind,0));
      const replies = await collect(s,1n), r = replies.find(r => r.tag === 2);
      assert(r && r.bytes.length === 256 && r.bytes.every((b,i) => b === expected[i%4]), `render mode ${kind}: ${JSON.stringify(replies.map(r=>({...r,bytes:r.bytes?.slice(0,4)})),(_,v)=>typeof v==='bigint'?String(v):v)}`);
      modes.push(kind); s.free();
    }
    const s = await WebDevice.make();
    s.submit(1n, fixture(1,2,0)); await collect(s,1n);
    const uploads = [];
    if(seed==='copy-upload')s.seedCopyUpload();
    for (const k of [64,65536]) {
      const frame = fixtureView(1,3,k); calls.length = 0;
      s.submit(BigInt(k),frame); await collect(s,BigInt(k));
      assert(calls.reduce((n,c) => n+c.bytes,0) === k, 'writeBuffer sizes sum to k');
      assert(calls.every(c => c.buffer === frame.buffer), 'uploads use the frame arena in place');
      uploads.push({k,bytes:k,calls:calls.length});
    }
    s.free();
    const t=await WebDevice.make(),texture=decodeFrame(fixture(1,12,0)).commands.find(c=>c.name==='CreateTexture');
    texture.desc.size={width:1,height:1};texture.desc.usage|=2;
    const data=Uint8Array.of(13,27,39,255),encoded=encodeFrame({commands:[texture,
      {name:'WriteTexture',texture:texture.handle,region:{x:0,y:0,width:1,height:1},bytes:{offset:0,length:4},bytes_per_row:4},
      {name:'ReadTexture',texture:texture.handle,into:0n}],bytes:data});
    const writeTexture=GPUQueue.prototype.writeTexture;let textureCall;
    GPUQueue.prototype.writeTexture=function(...args){textureCall={buffer:args[1].buffer,bytes:args[1].byteLength};return writeTexture.apply(this,args);};
    try {
      if(seed==='copy-texture')t.seedCopyTexture();
      t.submit(1n,encoded);const replies=await collect(t,1n),readback=replies.find(r=>r.tag===2);
      assert(readback&&readback.bytes.every((b,i)=>b===data[i]),'texture upload readback');
      assert(textureCall?.buffer===encoded.buffer&&textureCall.bytes===4,'writeTexture uses the frame arena in place');
    } finally {GPUQueue.prototype.writeTexture=writeTexture;t.free();}
    const counts=[];
    for (const draws of [100,1000]) {
      const s = await WebDevice.make();
      s.submit(1n, fixture(1,15,0)); await collect(s,1n);
      let count=0,records=0;const scan=testAccess(s).scan;
      testAccess(s).scan=function(bytes){const f=scan.call(this,bytes);if(seed==='reader-allocation')for(let i=0;i<f.commands.length;i++)f.commands[i]??={};records=f.commands.filter(Boolean).length;return f;};
      const restores=[];
      for (const [proto,names] of [[GPUDevice.prototype,['createCommandEncoder','pushErrorScope','popErrorScope']], [GPUCommandEncoder.prototype,['beginRenderPass','finish']], [GPURenderPassEncoder.prototype,['setPipeline','setBindGroup','setVertexBuffer','setIndexBuffer','draw','end']], [GPUQueue.prototype,['writeBuffer','submit']]])
        for (const name of names) { const f=proto[name]; proto[name]=function(...args){count++; const r=f.apply(this,args); if(seed==='excess-calls' && name==='setBindGroup') for(let j=0;j<8;j++){count++; f.apply(this,args);} return r;}; restores.push(()=>proto[name]=f); }
      try {
        const frame=fixture(1,16,draws),n=Number(new DataView(frame.buffer,frame.byteOffset).getBigUint64(8,true));
        s.submit(2n,frame); await collect(s,2n);
        assert(count<=2*n+12, `WebGPU calls ${count} exceed 2*n+12=${2*n+12}`);
        assert(records<=2,`decoded command records ${records} exceed bound 2 at ${draws} draws`);
        counts.push({draws,n,calls:count,bound:2*n+12,records,recordBound:2});
      } finally { restores.forEach(f=>f()); s.free(); }
    }
    return {adapter,repair:'refused; handles reused; four bytes',modes,uploads,textureUpload:{bytes:4,inPlace:true},counts};
  } finally { GPUQueue.prototype.writeBuffer=original; }
}
window.extraChecks=extra;
