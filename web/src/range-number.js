function controlNumber(value,step,min,max){
const trim=s=>s?.replace(/^\p{White_Space}+|\p{White_Space}+$/gu,'');
const number=(s,f)=>/^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(s)&&Number.isFinite(+s)?+s:f;
const lo=number(trim(min),0),hi=Math.max(lo,number(trim(max),100)),clamped=Math.min(hi,Math.max(lo,Number(value)));
step=trim(step);if(step?.toLowerCase()==='any')return clamped;
const parsed=number(step,1),size=parsed>0?parsed:1;
let snapped=lo+Math.floor((clamped-lo)/size+0.5)*size;
if(snapped>hi)snapped-=size;
const tidy=Math.round(Math.abs(snapped)*1e9)/1e9*Math.sign(snapped);
return Math.min(hi,Math.max(lo,tidy));
}
