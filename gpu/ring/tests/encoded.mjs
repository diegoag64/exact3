import { testAccess } from './tests/ring-test.mjs';
import { WebDevice } from './check/exact_gpu_web.js';
import { FrameReader } from './tests/ring-test.mjs';
import { decodeReplies } from './replies.mjs';
const assert=(ok,why)=>{if(!ok)throw Error(why);};
export async function terminal(d,id) {
  const replies=[];
  for(let n=0;n<600;n++) {
    replies.push(...decodeReplies(d.poll()));
    if(replies.some(r=>r.id===id&&[0,1,6].includes(r.tag))&&!d.pending())return replies;
    await new Promise(requestAnimationFrame);
  }
  throw Error('encoded reply missing');
}
export async function encodedChecks(seed='') {
  const d=await WebDevice.make();
  assert(typeof d.encode_fixture==='function'&&typeof d.submit_encoded==='function'&&typeof d.submit_bytes==='function','named encoded and bytes entries required');
  if(seed==='encoded-foreign')d.submit_encoded=d.submit_bytes;
  if(seed==='encoded-leak')d.seedRefusedHandles();
  for(const input of [new Uint8Array(32),{},structuredClone({})]) {
    d.submit_encoded(1n,input);const r=await terminal(d,1n);
    assert(r.some(r=>r.tag===6&&/encoder/.test(r.reason)),'foreign bytes cannot acquire encoder provenance');
  }
  const other=await WebDevice.make(),foreign=await other.encode_fixture(1,15,0);
  d.submit_encoded(2n,foreign);assert((await terminal(d,2n)).some(r=>r.tag===6),'foreign session token refused');other.free();
  for(const [kind,tag] of [[10,6],[11,0]]) {
    const f=await d.encode_fixture(1,kind,0);d.submit_encoded(BigInt(kind),f);
    const replies=await terminal(d,BigInt(kind));assert(replies.some(r=>r.tag===tag),'encoded creation refusal preserves repair handles');
  }
  d.free();
  const pictures=[];
  for(const kind of [0,12,13,14]) {
    const canvas=Object.assign(document.createElement('canvas'),{width:256,height:256}),p=await WebDevice.make(canvas);
    p.submit_encoded(1n,await p.encode_fixture(1,kind,0));const replies=await terminal(p,1n),r=replies.find(r=>r.tag===2);
    assert(r&&!replies.some(r=>[1,6].includes(r.tag)),`encoded picture ${kind}`);
    if(kind===0){const counts=[0,0,0];for(let i=0;i<r.bytes.length;i+=4)counts[r.bytes[i]?1:r.bytes[i+1]?2:0]++;assert(String(counts)==='52736,9600,3200','encoded recorded picture');}
    else {const rgba=kind===14?[0,0,255,255]:[255,0,0,255];assert(r.bytes.every((v,i)=>v===rgba[i%4]),`encoded render mode ${kind}`);}
    pictures.push(kind);p.free();
  }
  const s=await WebDevice.make();
  s.submit_encoded(1n,await s.encode_fixture(1,15,0));await terminal(s,1n);
  const counts=[];
  // Bounds precede the run: one command read, exactly the encoded command bytes, at both sizes.
  for(const draws of [100,1000]) {
    const token=await s.encode_fixture(1,16,draws);let reads=0,bytes=0;
    const take=FrameReader.prototype.take,scan=testAccess(s).scan;
    FrameReader.prototype.take=function(n){reads++;bytes+=n;return take.call(this,n);};
    if(seed==='encoded-rescan')testAccess(s).scan=function(...args){return scan.apply(this,args);};
    const visit=testAccess(s).visit;testAccess(s).visit=function(r,state){if(seed==='encoded-rescan'){const at=r.at;scan.call(this,r.bytes);r.at=at;}return visit.call(this,r,state);};
    try {
      s.submit_encoded(2n,token);const replies=await terminal(s,2n);
      assert(replies.some(r=>r.tag===0)&&!replies.some(r=>[1,6].includes(r.tag)),'encoded frame commits');
      const expected=2*draws+5,bound=draws*36+256;
      assert(bytes<=bound,`encoded read bytes ${bytes} exceed one traversal ${bound}`);
      counts.push({draws,commands:expected,reads,bytes,bound});
    } finally {FrameReader.prototype.take=take;testAccess(s).visit=visit;testAccess(s).scan=scan;}
  }
  const oldToken=await s.encode_fixture(2,11,0);
  const oldTokens=testAccess(s).encoded;
  s.destroy();await s.lost();s.poll();await s.recover();
  const checkLostToken=async id=>{
    s.submit_encoded(id,oldToken);
    assert((await terminal(s,id)).some(r=>r.tag===6&&/foreign encoder token/.test(r.reason)),'loss invalidates every pre-loss token');
  };
  await checkLostToken(3n);
  const currentTokens=testAccess(s).encoded;testAccess(s).encoded=oldTokens;
  let refused=false;
  try{await checkLostToken(4n);}catch(error){refused=/loss invalidates every pre-loss token/.test(error.message);}
  finally{testAccess(s).encoded=currentTokens;}
  assert(refused,'retaining the token map must fail the same loss check');
  s.free();return {lostTokens:'REFUSED',retainedTokenSeed:'REFUSED',provenance:'raw bytes and foreign session refused',repair:true,pictures,counts};
}
window.encodedChecks=encodedChecks;
