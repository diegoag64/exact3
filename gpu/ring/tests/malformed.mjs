import { testAccess } from './tests/ring-test.mjs';
import { frameSchema } from './frame-schema.mjs';
import { encodeFrame,decodeFrame } from './tests/frame-codec.mjs';
import { WebDevice,fixture } from './check/exact_gpu_web.js';
import { decodeReplies } from './replies.mjs';
import { hash } from './ring.mjs';
const assert=(ok,why)=>{if(!ok)throw Error(why);};
function checksum(bytes) {
  let h=0xcbf29ce484222325n;for(const b of bytes.subarray(0,-8))h=BigInt.asUintN(64,(h^BigInt(b))*0x100000001b3n);
  new DataView(bytes.buffer,bytes.byteOffset,bytes.byteLength).setBigUint64(bytes.length-8,h,true);return bytes;
}
// The declaration supplies every tag, length and handle position; the prefix exposes partial execution.
function corpus(bytes,allCuts=false) {
  const cases=[],view=new DataView(bytes.buffer,bytes.byteOffset,bytes.byteLength);let at=8;
  const add=(name,p,n)=>{const b=bytes.slice();b.fill(255,p,p+n);cases.push({name,bytes:checksum(b)});};
  const walk=(t,path)=>{
    if(typeof t==='string'){const n=t==='u8'||t==='bool'?1:t==='u64'?8:4;if(t==='bool')add(`${path}:bool`,at,n);at+=n;return;}
    if(t.record){if(String(t.record.map(r=>r[0]))==='index,generation')add(`${path}:generation`,at+4,4);for(const [k,v] of t.record)walk(v,`${path}.${k}`);}
    else if(t.variants){const p=at,tag=view.getUint32(at,true);at+=4;add(`${path}:tag`,p,4);for(const [k,v] of t.variants.find(r=>r[0]===tag)[2])walk(v,`${path}.${k}`);}
    else if(t.option){const p=at++;add(`${path}:option`,p,1);if(view.getUint8(p))walk(t.option,path);}
    else if(t.vec){const n=Number(view.getBigUint64(at,true));add(`${path}:length`,at,8);at+=8;if(t.vec==='u8')at+=n;else for(let i=0;i<n;i++)walk(t.vec,`${path}[${i}]`);}
    else for(let i=0;i<t.array[0];i++)walk(t.array[1],`${path}[${i}]`);
  };
  walk(frameSchema.record,'frame');
  for(const end of allCuts?Array.from({length:bytes.length-8},(_,i)=>i):[0,8,16,bytes.length-9])cases.push({name:`truncated:${end}`,bytes:checksum(new Uint8Array([...bytes.subarray(0,end),...new Uint8Array(8)]))});
  const trailing=new Uint8Array(bytes.length+1);trailing.set(bytes.subarray(0,-8));cases.push({name:'trailing',bytes:checksum(trailing)});
  return cases.map(c=>({...c,arenaLength:decodeFrame(bytes,true).bytes.length}));
}
function live(c) {
  const bytes=c.bytes.slice(),view=new DataView(bytes.buffer);
  if(bytes.length>=8)view.setUint32(4,frameSchema.version+0x80000000,true);
  const end=bytes.length-8,headers=end-c.arenaLength;
  if(headers>=8)view.setBigUint64(end,hash(bytes.subarray(0,headers)),true);
  return bytes;
}
async function drain(d,id) {
  const all=[];
  for(let i=0;i<600;i++){all.push(...decodeReplies(d.poll()));if(all.some(r=>r.id===id&&[0,1,6].includes(r.tag))&&!d.pending())return all;await new Promise(requestAnimationFrame);}
  throw Error('malformed frame reply missing');
}
async function entry(mode,seed='',steady=false) {
  const canvas=Object.assign(document.createElement('canvas'),{width:256,height:256});let d=await WebDevice.make(canvas);
  d.submit(1n,fixture(1,steady?15:2,0));await drain(d,1n);
  const scene=decodeFrame(fixture(1,0,0)),prefix=decodeFrame(fixture(1,3,4)).commands[0];
  const frames=steady?corpus(fixture(1,17,4)):corpus(encodeFrame({commands:[prefix,...scene.commands],bytes:scene.bytes}));
  const hex=await (await fetch('./frame-cases.hex')).text();
  const generated=hex.trim().split('\n').map(line=>decodeFrame(Uint8Array.from(line.match(/../g).slice(4),h=>parseInt(h,16)),true));
  const sampler=generated.find(f=>f.commands[0].name==='CreateSampler');sampler.bytes=new Uint8Array();
  if(!steady){
    frames.push(...corpus(encodeFrame(sampler),true).map(c=>({...c,repair:encodeFrame(sampler)})));
    frames.push({name:'retirement-before-fault',repair:encodeFrame(sampler),arenaLength:0,bytes:encodeFrame({commands:[sampler.commands[0],{name:'Destroy',kind:{name:'Buffer'},handle:{index:99,generation:1}},{name:'EndRenderPass'}],bytes:new Uint8Array()})});
  }
  const seedSession=()=>{
  if(seed==='malformed-partial'&&mode==='bytes') {const submit=d.submit_bytes;d.submit_bytes=function(...args){testAccess(this).raw.queue.writeBuffer(testAccess(this).lookup('Buffer',{index:99,generation:1}).value,0,new Uint8Array(4));return submit.apply(this,args);};}
  if(seed==='encoded-fault'&&mode==='encoded'){const reply=testAccess(d).reply;testAccess(d).reply=function(id,body){if(body.name==='Fault')body.reason='fault';return reply.call(this,id,body);};}
  if(seed==='encoded-retirement'&&mode==='encoded') {
    const execute=testAccess(d).execute,check=testAccess(d).checkCommand;
    testAccess(d).execute=function(frame,id,staged,...args){this.retirementSeed=staged;return execute.call(this,frame,id,staged,...args);};
    testAccess(d).checkCommand=function(c,s,overlay){check.call(this,c,s,overlay);if(c.name==='Destroy'&&this.retirementSeed)testAccess(this).insert(this.retirementSeed,c.kind.name,c.handle.index,overlay.get(c.kind.name).get(c.handle.index));};
  }
  };seedSession();
  let calls=0,partialCases=0;const restores=[];
  for(const [proto,names] of [[GPUQueue.prototype,['writeBuffer','writeTexture','submit']],
    [GPUDevice.prototype,['pushErrorScope','popErrorScope','createCommandEncoder','createBuffer','createTexture','createSampler','createShaderModule','createBindGroupLayout','createBindGroup','createPipelineLayout','createRenderPipeline','createRenderPipelineAsync']],
    [GPUTexture.prototype,['createView']],[GPUCommandEncoder.prototype,['beginRenderPass','finish','copyTextureToBuffer','copyTextureToTexture']],
    [GPURenderPassEncoder.prototype,['setPipeline','setBindGroup','setVertexBuffer','setIndexBuffer','setViewport','setScissorRect','draw','drawIndexed','drawIndirect','drawIndexedIndirect','end']]])for(const name of names){const f=proto[name];proto[name]=function(...args){calls++;return f.apply(this,args);};restores.push(()=>proto[name]=f);}
  try {
    for(const [i,c] of frames.entries()) {
      const id=BigInt(i+2),token=mode!=='bytes'?await d.encode_fixture(1,steady?17:0,4):null;
      if(token){Object.assign(testAccess(d).encoded.get(token),{bytes:mode==='live'?live(c):c.bytes,arenaLength:c.arenaLength});if(testAccess(d).validator)testAccess(d).validator.prepare=()=>null;}
      const before=calls;
      if(token)d.submit_encoded(id,token);else d.submit_bytes(id,c.bytes);
      const replies=await drain(d,id);
      assert(replies.some(r=>r.id===id&&[1,6].includes(r.tag)),`${c.name}: malformed frame must reply with refusal or fault`);
      assert(!replies.some(r=>r.tag===0),`${c.name}: malformed frame committed`);
      if(mode==='bytes')assert(calls===before,`${c.name}: malformed frame executed partially`);
      else if(calls>before){partialCases++;assert(replies.some(r=>r.tag===1&&/part-way/.test(r.reason)),`${c.name}: partial execution must be named`);}
      d.submit_bytes(799n,c.repair??fixture(1,steady?3:0,4));const repaired=await drain(d,799n);
      assert(repaired.some(r=>r.tag===0)&&!repaired.some(r=>[1,6].includes(r.tag)),`${c.name}: failed handles reusable`);
      d.submit_bytes(800n,fixture(1,3,4));const usable=await drain(d,800n);assert(usable.some(r=>r.tag===0)&&!usable.some(r=>[1,6].includes(r.tag)),`${c.name}: session remains usable`);
      d.free();
      if(i+1<frames.length){d=await WebDevice.make(canvas);d.submit(1n,fixture(1,steady?15:2,0));await drain(d,1n);seedSession();}
    }
  } finally {restores.forEach(f=>f());}
  return {cases:frames.length,replies:frames.length,partialCases,zeroCalls:mode==='bytes',usableAfterEach:true,repaired:true};
}
export async function malformed(seed=''){return {bytes:await entry('bytes',seed),encoded:await entry('encoded',seed),live:await entry('live',seed),steadyBytes:await entry('bytes',seed,true),steadyEncoded:await entry('encoded',seed,true),steadyLive:await entry('live',seed,true)};}
window.malformedChecks=malformed;
