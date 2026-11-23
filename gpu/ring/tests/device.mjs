import { testAccess } from '../tests/ring-test.mjs';
import { decodeFrame,encodeFrame } from '../tests/frame-codec.mjs';
import { RingDevice } from '../tests/ring-test.mjs';
import { make, compiled } from '../page.mjs';
const module=await compiled;
function build(method,args,view=false){const wasm=new WebAssembly.Instance(module).exports,s=wasm.session_new(1);wasm[method](s,...args);const result=new Uint8Array(wasm.memory.buffer,wasm.output(s),wasm.output_len(s));if(view)return result;const copy=result.slice();wasm.session_free(s);return copy;}
export const fixture=(g,kind,k)=>build('fixture',[g,kind,k]);
export const fixtureView=(g,kind,k)=>build('fixture',[g,kind,k],true);
export const fixtureSurface=(g,id,side,slot)=>build('fixture_surface',[g,id,side,slot]);
export default async function init() {}
export class WebDevice extends RingDevice {
  static make(canvas){return make(canvas,WebDevice);}
  constructor(raw,options){
    const stats={written:0n,excess:false};
    const wrap=raw=>{
      const queue=raw.queue;
      queue.writeBuffer=(buffer,offset,bytes,...rest)=>{
        const data=stats.excess?new Uint8Array(buffer.size):stats.copy?bytes.slice():bytes;
        stats.written+=BigInt(rest[1]??data.byteLength);
        return GPUQueue.prototype.writeBuffer.call(queue,buffer,offset,data,...rest);
      };
      return raw;
    };
    const request=options.request;
    super(wrap(raw),{...options,request:async()=>wrap(await request())});this.stats=stats;
  }
  destroy(){testAccess(this).raw.destroy();}
  failRecoveryOnce(){this.failOnce=true;}
  async recover(){if(this.failOnce){this.failOnce=false;throw Error('forced recovery failure; fix: retry');}return super.recover();}
  seedQueueOrder(){const original=testAccess(this).advance;testAccess(this).advance=function(){if(testAccess(this).staged?.ready){testAccess(this).waiting.reverse();testAccess(this).advance=original;}return original.call(this);};}
  seedExcessUpload(value){this.stats.excess=value;}
  seedLossGuard(){testAccess(this).dead=false;}
  seedStaleHandle(){if(testAccess(this).validator)testAccess(this).validator.prepare=()=>null;const ref=testAccess(this).reference;testAccess(this).reference=function(kind,index,g,staged){return ref.call(this,kind,index,testAccess(this).epoch,staged);};}
  uploaded(){return this.stats.written;}
  seedRefusedHandles(){const finish=testAccess(this).finish;testAccess(this).finish=function(work){if(work.refusal)for(const [kind,entries] of work.objects)for(const [index,entry] of entries)testAccess(this).insert(testAccess(this).objects,kind,index,entry);return finish.call(this,work);};}
  seedEarlyUpload(){const finish=testAccess(this).finish;testAccess(this).finish=function(work){if(work.refusal)testAccess(this).raw.queue.writeBuffer(work.objects.get('Buffer').get(99).value,0,work.frame.bytes);return finish.call(this,work);};}
  seedCopyTexture(){const arena=testAccess(this).arena;testAccess(this).arena=function(...args){return arena.apply(this,args).slice();};}
  seedCopyUpload(){this.stats.copy=true;}
  seedRenderMode(mode){
    const create=testAccess(this).create;testAccess(this).create=function(c,...args){if(mode==='depth-only'&&c.name==='CreateRenderPipeline'&&c.handle.index===1)c.desc.depth.write=false;return create.call(this,c,...args);};
    const submit=this.submit;this.submit=function(id,bytes){const frame=decodeFrame(bytes);for(const c of frame.commands){if(mode==='indexed-strip'&&c.name==='DrawIndexed')c.indices.end=0;if(mode==='resolve'&&c.name==='BeginRenderPass')c.desc.colors[0].resolve=null;}return submit.call(this,id,encodeFrame(frame));};
  }
}
