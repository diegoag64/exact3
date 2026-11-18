const controlDirty=new Set();
addEventListener('input',e=>{const n=e.target;if(n._control&&!n._controlReader&&r.contains(n))controlDirty.add(n)},true);
function controlFlush(){for(const n of controlDirty)if(r.contains(n))controlRepair(n);controlDirty.clear();}
