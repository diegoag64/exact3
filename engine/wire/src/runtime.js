// Compact after a fourfold fall, so deletion history cannot retain peak storage.
class Storage {
  constructor(rows) {this.raw=new Map(rows);this.peak=this.raw.size;}
  get size() {return this.raw.size;}
  get(key) {return this.raw.get(key);}
  has(key) {return this.raw.has(key);}
  set(key,value) {this.raw.set(key,value);this.peak=Math.max(this.peak,this.raw.size);return this;}
  delete(key) {const removed=this.raw.delete(key);if(this.peak>4*this.size){this.raw=new Map(this.raw);this.peak=this.size;}return removed;}
  entries() {return this.raw.entries();}
  [Symbol.iterator]() {return this.entries();}
}
/*primitives*/
const encoder=new TextEncoder(), decoder=new TextDecoder('utf-8',{fatal:true,ignoreBOM:true});
export function write(m,work) {
  const spec=layout[m.kind]; if(!spec||spec.zero_correlation&&m.envelope.correlation!==0n) throw Failure.Malformed;
  const parts=[...envelope,...spec.fields], values={...m.envelope,...m};
  let size=1; const blobs={};
  for(const field of parts) {
    const [name,type]=field.split(':'), value=values[name];
    if(type==='text'||type==='bytes') {
      if(type==='text'&&typeof value!=='string'||type==='bytes'&&!(value instanceof Uint8Array)) throw Failure.Malformed;
      if(type==='text'&&value.length>MAX_TEXT) throw Failure.PayloadTooLarge;
      const bytes=type==='text'?encoder.encode(value):value;
      if(type==='text'&&decoder.decode(bytes)!==value) throw Failure.Malformed;
      if(bytes.length>(type==='text'?MAX_TEXT:MAX_PAYLOAD)) throw Failure.PayloadTooLarge;
      blobs[name]=bytes; size+=4+bytes.length;
    } else {
      if(type==='u64'?(typeof value!=='bigint'||value<0n||value>0xffffffffffffffffn):(!Number.isInteger(value)||value<0||value>(type==='u16'?65535:255))) throw Failure.Malformed;
      if(type!=='u64'&&type!=='u16'&&type!=='u8'&&!Object.values(type==='Failure'?Failure:Verdict).includes(value)) throw Failure.Malformed;
      size+=type==='u64'?8:type==='u16'?2:1;
    }
  }
  const out=new Uint8Array(size), view=new DataView(out.buffer); let at=0;
  for(const [i,field] of [...envelope,'kind:u8',...spec.fields].entries()) {
    const [name,type]=field.split(':'), value=name==='kind'?m.kind:values[name];
    if(type==='text'||type==='bytes') {
      let bytes=blobs[name]; /*write-view*/ view.setUint32(at,bytes.length,true); at+=4; out.set(bytes,at); at+=bytes.length;
    } else if(type==='u64') {view.setBigUint64(at,value,true);at+=8;}
    else if(type==='u16') {view.setUint16(at,value,true);at+=2;}
    else {out[at++]=value;}
  }
  return out;
}
export function read(input,work) {
  const bytes=input instanceof Uint8Array?input:new Uint8Array(input), view=new DataView(bytes.buffer,bytes.byteOffset,bytes.byteLength);
  preflight(bytes);
  let at=0;
  const take=n=>{if(n>bytes.length-at) throw Failure.Malformed; const start=at;at+=n;return start;};
  const field=(name,type)=>{
    if(type==='text'||type==='bytes') {
      const n=view.getUint32(take(4),true); if(n>(type==='text'?MAX_TEXT:MAX_PAYLOAD)) throw Failure.PayloadTooLarge;
      const start=take(n);let part=bytes.subarray(start,start+n);/*read-view*/
      if(type==='bytes') return part.slice();
      try{return decoder.decode(part);}catch{throw Failure.Malformed;}
    }
    if(type==='u64') return view.getBigUint64(take(8),true);
    if(type==='u16') return view.getUint16(take(2),true);
    const n=bytes[take(1)];
    if(type!=='u8'&&!Object.values(type==='Failure'?Failure:Verdict).includes(n)) throw Failure.Malformed;
    return n;
  };
  const m={envelope:{}};
  for(const f of envelope) {const [n,t]=f.split(':');m.envelope[n]=field(n,t);}
  if(m.envelope.version!==VERSION) throw Failure.VersionDisagreement;
  m.kind=field('kind','u8'); const spec=layout[m.kind]; if(!spec) throw Failure.Malformed;
  for(const f of spec.fields) {const [n,t]=f.split(':');m[n]=field(n,t);}
  if(spec.zero_correlation&&m.envelope.correlation!==0n) throw Failure.Malformed;
  /*read-result*/
  return m;
}
// postMessage transfers this buffer; successful posting detaches every sender view.
export function post(port,message,work) {
  const bytes=write(message,work);port.postMessage(bytes.buffer,[bytes.buffer]);return bytes;
}

export function receive(table,context,bytes,check,work) {
  let frame;
  try {frame=read(bytes,work);} catch(failure) {
    const verdict=readRefusals[failure];
    if(verdict===undefined) throw failure;
    return {decision:{verdict,spend:false}};
  }
  const admission=admitted(table,context,frame,true,work);let decision=admission.decision;
  if(decision.verdict===Verdict.Accepted&&layout[frame.kind].name==='Reply'&&frame.failure===Failure.None) {
    const entry=admission.entry;entry.phase=Phase.Checking;
    let typed=false;try {typed=check(frame,admission.entry);} catch {}
    if(entry.phase===Phase.Checking)entry.phase=Phase.Live;
    decision=admitted(table,context,frame,true,work).decision;
    if(decision.verdict===Verdict.Accepted)decision=valueDecision(typed);
  }
  return {frame,decision};
}

export function setOwner(entry,owner) {return Reference.ownerTransition(entry,owner);}

export class Reference {
  constructor(session,work) {this.session=session;this.suspended=false;this.generations=new Entries();this.lastGeneration=0n;this.lastCorrelation=null;this.entries=new Entries();this.sources=new Entries();/*reference-work*/}
  /*lifecycle*/
  retainedSlots() {return this.entries.peak+this.sources.peak+this.generations.peak;}
  remembered() {return 2+this.generations.size+this.entries.size+this.sources.size;}
  receive(carrier_generation,generation,bytes,check,work) {
    /*entry-work*/
    const c={session:this.session,generation,carrier_generation,suspended:this.suspended,highest_correlation:this.lastCorrelation??0n,retired_generation:this.generations.has(carrier_generation)?0n:carrier_generation};
    const result=receive(this.entries,c,bytes,(frame,entry)=>{try{return check(frame,entry);}finally{c.suspended=this.suspended;c.retired_generation=this.generations.has(carrier_generation)?0n:carrier_generation;}},work);
    const failure=result.decision.verdict===Verdict.VersionDisagreement?Failure.VersionDisagreement:
      result.decision.verdict===Verdict.Control&&retiringFailures.includes(result.frame?.failure)?result.frame.failure:undefined;
    result.ended=failure!==undefined?this.retire(carrier_generation,failure):[];
    if(failure===undefined&&result.decision.spend) {this.spend(result.frame.envelope.correlation);}
    return result;
  }
}
