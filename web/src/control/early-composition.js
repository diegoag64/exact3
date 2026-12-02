const ime=r._ime=new AbortController();
r.oninput=e=>{
  const n=e.target;
  if(e.type!=='input'||e.isTrusted)n.composing=e.type==='compositionstart'||e.isComposing;
  /*control.edit*/
};
for(const type of ['compositionstart','compositionend'])r.addEventListener(type,r.oninput,{signal:ime.signal});
