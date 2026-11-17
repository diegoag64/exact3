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
    let typed=false;try {typed=check(frame,admission.entry);} catch {}
    decision=valueDecision(typed);
  }
  return {frame,decision};
}

export function setOwner(entry,owner) {
  if(entry.owner===Owner.Gone) return false;
  entry.owner=owner;
  const cancel=entry.phase===Phase.Live&&(owner===Owner.Inactive||owner===Owner.Gone);
  if(cancel) entry.phase=Phase.Cancelled;
  return cancel;
}

export class Reference {
  constructor(session,work) {this.session=session;this.generations=new Entries();this.lastGeneration=0n;this.lastCorrelation=0n;this.entries=new Entries();this.sources=new Entries();/*reference-work*/}
  start() {
    if(this.lastGeneration===0xffffffffffffffffn) throw Error('generation exhausted; end this session');
    this.generations.set(++this.lastGeneration,true);return this.lastGeneration;
  }
  issue(carrier_generation,source,generation,signature) {
    if(!this.generations.has(carrier_generation)) throw Failure.Retired;
    if(typeof signature!=='bigint'||signature<0n||signature>0xffffffffffffffffn)throw Failure.Malformed;
    if(encoder.encode(source).length>MAX_TEXT)throw Failure.PayloadTooLarge;
    if(this.lastCorrelation===0xffffffffffffffffn) throw Error('correlation exhausted; end this session');
    const correlation=++this.lastCorrelation;
    this.entries.set(correlation,{session:this.session,generation,carrier_generation,owner:Owner.Active,phase:Phase.Live,signature});
    this.sources.set(correlation,source);return correlation;
  }
  setOwner(correlation,owner) {
    const entry=this.entries.get(correlation),cancelled=entry?setOwner(entry,owner):false;
    if(cancelled) {this.entries.delete(correlation);this.sources.delete(correlation);}
    return cancelled;
  }
  remembered() {return 2+this.generations.size+this.entries.size+this.sources.size;}
  retire(generation,failure) {
    this.generations.delete(generation);const ended=[];
    for(const [correlation,entry] of this.entries) if(entry.carrier_generation===generation) {
      ended.push({correlation,source:this.sources.get(correlation),failure});this.entries.delete(correlation);this.sources.delete(correlation);
    }
    return ended;
  }
  receive(carrier_generation,generation,bytes,check,work) {
    /*entry-work*/
    const c={session:this.session,generation,carrier_generation,suspended:false,highest_correlation:this.lastCorrelation,retired_generation:this.generations.has(carrier_generation)?0n:carrier_generation};
    const result=receive(this.entries,c,bytes,check,work);
    const failure=result.decision.verdict===Verdict.VersionDisagreement?Failure.VersionDisagreement:
      [Verdict.Control,Verdict.Accepted].includes(result.decision.verdict)&&retiringFailures.includes(result.frame?.failure)?result.frame.failure:undefined;
    result.ended=failure!==undefined?this.retire(carrier_generation,failure):[];
    if(failure===undefined&&result.decision.spend) {this.entries.delete(result.frame.envelope.correlation);this.sources.delete(result.frame.envelope.correlation);}
    return result;
  }
}
