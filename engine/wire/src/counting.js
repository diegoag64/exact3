// Only the development artifact includes these observed primitives.
export class Entries extends Map {
  constructor(rows,work) {super(rows);this.work=work;}
  set(key,value) {if(this.work)this.work.lookups++;return super.set(key,value);}
  has(key) {if(this.work)this.work.lookups++;return super.has(key);}
  delete(key) {if(this.work)this.work.lookups++;return super.delete(key);}
  get(key) {if(this.work)this.work.lookups++;return super.get(key);}
  *entries() {for(const row of super.entries()){if(this.work)this.work.lookups++;yield row;}}
  [Symbol.iterator]() {return this.entries();}
  *keys() {for(const [key] of this.entries())yield key;}
  *values() {for(const [,value] of this.entries())yield value;}
}
function tracked(bytes,work,key) {
  if(!work)return bytes;
  let proxy;
  proxy=new Proxy(bytes,{get(target,property) {
    if(typeof property==='string'&&/^(0|[1-9][0-9]*)$/.test(property)) {work[key]++;return target[property];}
    if(property===Symbol.iterator)return function*(){for(let i=0;i<target.length;i++)yield proxy[i];};
    if(property==='slice')return (start,end)=>Uint8Array.from(tracked(target.subarray(start,end),work,key));
    if(property==='subarray')return (start,end)=>tracked(target.subarray(start,end),work,key);
    const value=Reflect.get(target,property,target);return typeof value==='function'?value.bind(target):value;
  }});
  return proxy;
}
