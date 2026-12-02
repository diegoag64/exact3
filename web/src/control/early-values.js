const seen=new Map();
const edit=n=>{
  const v=n.value;
  if(v===(seen.get(n)??n.defaultValue))return;
  seen.set(n,v);q.push([n,v]);
};
const sample=except=>{
  /*control.order*/
  for(const n of r.querySelectorAll('/*control.fields*/')){
    if(n===except)continue;
    /*control.visit*/
  }
  /*control.last*/
};
