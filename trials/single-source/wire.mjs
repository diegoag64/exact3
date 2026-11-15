export function encode(x) {
  if(typeof x==='number') {
    const bits=new DataView(new ArrayBuffer(8));bits.setFloat64(0,Number.isNaN(x)?NaN:x);
    return {$bits:bits.getBigUint64(0).toString()};
  }
  if(Array.isArray(x))return x.map(encode);
  return x;
}
export function decode(x) {
  if(x && !Array.isArray(x) && typeof x==='object' && '$bits' in x) {
    const bits=new DataView(new ArrayBuffer(8));bits.setBigUint64(0,BigInt(x.$bits));return bits.getFloat64(0);
  }
  return Array.isArray(x)?x.map(decode):x;
}
export const key=x=>JSON.stringify(encode(x));
export const same=(a,b)=>key(a)===key(b);
export function wireCase(c) {return {...c,args:encode(c.args)};}
