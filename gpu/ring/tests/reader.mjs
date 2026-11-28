import assert from 'node:assert/strict';
import { readFile, mkdir, writeFile } from 'node:fs/promises';
import { readCommand } from '../command-reader.mjs';
import { decodeFrame } from './frame-codec.mjs';
import { testSource } from './access.mjs';
await mkdir(new URL('../dist',import.meta.url),{recursive:true});
await writeFile(new URL('../dist/reader-test.mjs',import.meta.url),testSource(await readFile(new URL('../ring.mjs',import.meta.url),'utf8')).replaceAll("from './","from '../"));
const { FrameReader } = await import('../dist/reader-test.mjs');
const hot={
  SetPipeline:c=>['setPipeline',c.handle.index],SetBindGroup:c=>['setBindGroup',c.index,c.handle.index],
  SetVertexBuffer:c=>['setVertexBuffer',c.slot,c.buffer.index,Number(c.offset),Number(c.size)],
  SetIndexBuffer:c=>['setIndexBuffer',c.buffer.index,c.format.name.toLowerCase(),Number(c.offset),Number(c.size)],
  SetViewport:c=>['setViewport',...Object.values(c.viewport).map(bits=>{const b=new DataView(new ArrayBuffer(4));b.setUint32(0,bits,true);return b.getFloat32(0,true);})],
  SetScissor:c=>['setScissorRect',...Object.values(c.rect)],
  SetBlendConstant:c=>['setBlendConstant',Object.values(c.constant).map(bits=>{const b=new DataView(new ArrayBuffer(4));b.setUint32(0,bits,true);return b.getFloat32(0,true);})],
  Draw:c=>['draw',c.vertices.end-c.vertices.start,c.instances.end-c.instances.start,c.vertices.start,c.instances.start],
  DrawIndexed:c=>['drawIndexed',c.indices.end-c.indices.start,c.instances.end-c.instances.start,c.indices.start,c.base_vertex,c.instances.start],
  DrawIndirect:c=>['drawIndirect',c.buffer.index,Number(c.offset)],DrawIndexedIndirect:c=>['drawIndexedIndirect',c.buffer.index,Number(c.offset)],
};
export async function readerCheck(seed='') {
  let cases=0,descriptors=0;
  for(const line of (await readFile('gpu/ring/tests/frame-cases.hex','utf8')).trim().split('\n')) {
    const bytes=Buffer.from(line,'hex').subarray(4),c=decodeFrame(bytes,true).commands[0];
    const r=new FrameReader(bytes);assert.equal(r.length(),1);assert.equal(r.u32(),c.tag);
    if(!hot[c.name]){const frame={commands:[]};readCommand(c.tag,r,{run:false,frame,index:0,check(){}});assert.deepEqual(frame.commands[0],c,'generated descriptors equal the Rust corpus');descriptors++;continue;}
    const expected=hot[c.name](c),calls=[],refs=[];
    if(seed==='reader-field'&&c.name==='SetBindGroup'){const view=r.view;r.view=new Proxy(view,{get:(o,k)=>k==='getUint32'?(p,le)=>o.getUint32(p,le)+(p===20?1:0):typeof o[k]==='function'?o[k].bind(o):o[k]});}
    const s={run:true,pass:new Proxy({}, {get:(_,name)=>(...args)=>calls.push([name,...args])}),ref:(kind,index,generation)=>{refs.push({kind,index,generation});return {value:index,desc:{targets:[]}};}};
    if(expected.some(v=>typeof v==='number'&&Number.isInteger(v)&&!Number.isSafeInteger(v)))assert.throws(()=>readCommand(c.tag,r,s),/integer exceeds/);
    else if(c.name==='SetBlendConstant'&&!expected[1].every(v=>v>=0&&v<=1))assert.throws(()=>readCommand(c.tag,r,s),/invalid blend constant/);
    else {
      readCommand(c.tag,r,s);
      assert.deepEqual(calls,[expected],'generated fixed offsets preserve every hot command field');
      for(const ref of refs)assert.equal(ref.generation,(c.handle??c.buffer).generation,'handle generation reaches preflight');
      assert.equal(r.at,bytes.length-19,'one command consumes exactly its declared fields');
    }
    cases++;
  }
  // A frame of the version before texture layers is refused as a version, not read as one of four layers.
  const before=Buffer.from((await readFile('gpu/ring/tests/frame-v3.hex','utf8')).trim(),'hex');
  assert.throws(()=>new FrameReader(before),/wire version/,'a frame of version 3 is refused as a version');
  assert(cases>=100);console.log(JSON.stringify({generatedHotCases:cases,generatedDescriptorCases:descriptors}));return {hot:cases,descriptors};
}
if(import.meta.main)await readerCheck(process.argv[2]);
