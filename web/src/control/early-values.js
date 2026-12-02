const seen=new Map();
const edit=n=>{
  const v=n.value;
  if(v===(seen.get(n)??n.defaultValue))return;
  seen.set(n,v);q.push([n,v]);
};
const sample=except=>{
  const active=document.activeElement;
  let last;
  for(const n of r.querySelectorAll('input:not([type=checkbox],[type=range]),textarea')){
    if(n===except)continue;
    if(n===active)last=n;else edit(n);
  }
  if(last)edit(last);
};
