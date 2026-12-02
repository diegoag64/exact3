let controlShown=document.readyState==='complete'&&performance.getEntriesByType('navigation')[0]?.loadEventEnd>0;
const controlShowWrites=new Map(),controlShowDone=new WeakSet();
addEventListener('pageshow',function publishRestoredChoices(e){
  if(e.persisted)return;
  controlShown=true;
  for(const write of controlShowWrites.values())write();
  controlShowWrites.clear();
},{capture:true,once:true});
