const captured=controlRestored?.has(n),key=captured&&(n.type==='checkbox'?'checked':n.localName==='select'?'selectedIndex':n.type==='range'?'value':null);
if(key&&!controlShowDone.has(n)){
  if(controlShown){controlShowDone.add(n);controlRepair(n,true);return;}
  const shown=n[key];
  controlShowWrites.set(n,()=>{
    if(r.contains(n)&&n.model===value&&n[key]===shown){controlShowDone.add(n);n[key]=shown;}
  });
}
controlRepair(n,!captured);
