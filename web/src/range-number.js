function controlNumber(value,step,min,max){
const number=(s,f)=>s!=null&&String(s).trim()!==''&&Number.isFinite(Number(s))?Number(s):f;
const lo=number(min,0),hi=Math.max(lo,number(max,100)),clamped=Math.min(hi,Math.max(lo,Number(value)));
if(step?.trim().toLowerCase()==='any')return clamped;
const parsed=number(step,1),size=parsed>0?parsed:1;
let snapped=lo+Math.floor((clamped-lo)/size+0.5)*size;
if(snapped>hi)snapped-=size;
const tidy=Math.round(Math.abs(snapped)*1e9)/1e9*Math.sign(snapped);
return Math.min(hi,Math.max(lo,tidy));
}
