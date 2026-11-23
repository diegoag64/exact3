import { frameSchema } from '../frame-schema.mjs';
import { hash,encodeWire } from '../ring.mjs';
const fail = why => { throw Error(why); };
const number=Number;
const bytesOf=input=>ArrayBuffer.isView(input)?new Uint8Array(input.buffer,input.byteOffset,input.byteLength):new Uint8Array(input);
function reader(type) {
  if(typeof type==='string') return r => r.number(type);
  if(type.record) { const fields=type.record.map(([key,t])=>[key,reader(t)]); return r=>{const out={};for(const [key,read] of fields) out[key]=read(r); return out;}; }
  if(type.variants) {
    const rows=new Map(type.variants.map(([tag,name,fields])=>[tag,{name,read:reader({record:fields})}]));
    return r=>{const tag=r.number('u32'),row=rows.get(tag); if(!row) fail('unknown wire tag'); return {tag,name:row.name,...row.read(r)};};
  }
  if(type.option) {const read=reader(type.option);return r=>r.number('bool')?read(r):null;}
  if(type.vec) {const read=reader(type.vec);return r=>{const n=number(r.number('u64'));if(n>r.end-r.at) fail('vector length');if(type.vec==='u8')return r.blob(n);return Array.from({length:n},()=>read(r));};}
  if(type.array) {const [n,t]=type.array,read=reader(t);return r=>Array.from({length:n},()=>read(r));}
  fail('unsupported schema primitive');
}
function decode(input,schema,read,checksum) {
  const bytes=bytesOf(input),view=new DataView(bytes.buffer,bytes.byteOffset,bytes.byteLength);
  const r={at:0,end:bytes.length-8,take(n){if(n<0||n>this.end-this.at)fail('wire length');const p=this.at;this.at+=n;return p;},
    blob(n){const p=this.take(n);return bytes.subarray(p,p+n);},
    number(t){
      if(t==='string') return new TextDecoder('utf-8',{fatal:true}).decode(this.blob(number(this.number('u64'))));
      if(t==='bool'){const b=this.number('u8');if(b>1)fail('option or bool tag');return b===1;}
      const n=t==='u8'?1:t==='u64'?8:4,p=this.take(n);
      return t==='u8'?view.getUint8(p):t==='u64'?view.getBigUint64(p,true):t==='i32'?view.getInt32(p,true):view.getUint32(p,true);
    }};
  if(bytes.length<16)fail('truncated frame');
  if(checksum&&view.getBigUint64(r.end,true)!==hash(bytes.subarray(0,r.end)))fail('checksum mismatch');
  if(String.fromCharCode(...r.blob(4))!==schema.magic||r.number('u32')!==schema.version)fail('wire version');
  const result=read(r);if(r.at!==r.end)fail('trailing bytes');return result;
}
const readFrame=reader(frameSchema.record);
export const decodeFrame=(input,checksum=false)=>decode(input,frameSchema,readFrame,checksum);
export const encodeFrame=frame=>encodeWire(frame,frameSchema,frameSchema.record);
