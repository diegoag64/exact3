const controlDirty=new Set(),controlObserve=e=>{const n=e.target;if(n._control&&!n._controlReader)controlDirty.add(n)};
r.addEventListener('input',controlObserve,true);
function controlFlush(){for(const n of controlDirty)if(r.contains(n))controlRepair(n);controlDirty.clear();}
