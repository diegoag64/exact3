import { RingDevice } from './ring.mjs';
export { decodeReplies } from './shared/replies.mjs';
import { decodeReplies } from './shared/replies.mjs';
export const compiled = WebAssembly.compileStreaming(fetch(new URL('./fixture.wasm',import.meta.url)));
class Validation {
  constructor(module){this.wasm=new WebAssembly.Instance(module).exports;this.ptr=this.wasm.session_new(1);}
  bytes(){return new Uint8Array(this.wasm.memory.buffer,this.wasm.output(this.ptr),this.wasm.output_len(this.ptr));}
  prepare(bytes,id){
    const input=this.wasm.input(this.ptr,bytes.length);
    new Uint8Array(this.wasm.memory.buffer,input,bytes.length).set(bytes);
    return this.wasm.prepare(this.ptr,id)?null:decodeReplies(this.bytes())[0].body.refusal;
  }
  finish(commit){this.wasm.finish(this.ptr,Number(commit));}
  surface(id,attached){this.wasm.surface(this.ptr,id,Number(attached));}
  reset(g,surfaces){this.free();this.ptr=this.wasm.session_new(g);for(const id of surfaces)this.surface(id,true);}
  free(){this.wasm.session_free(this.ptr);}
}
async function request() {
  if(!navigator.gpu)throw Error('WebGPU unavailable; fix: enable WebGPU in a supported secure browser');
  const adapter=await navigator.gpu.requestAdapter();
  if(!adapter)throw Error('WebGPU adapter unavailable; fix: enable a hardware adapter');
  return adapter.requestDevice();
}
export async function make(canvas,Type=RingDevice){
  const raw=await request(),module=await compiled;
  const validator=WebAssembly.Module.exports(module).some(e=>e.name==='prepare')?new Validation(module):null;
  const d=new Type(raw,{validator,request});
  if(canvas!==undefined)await d.attach(0,canvas);return d;
}
export const open=canvas=>make(canvas);
