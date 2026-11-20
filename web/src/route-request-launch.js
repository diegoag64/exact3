const held=new Map(),address=location.pathname+location.search+location.hash;
let launchEntry=navigation.currentEntry,entry;
/*work{*/const work={starts:0,probes:0,promoted:0,retired:0};/*}else{*//*}work*/
function entryProjection(entry){
  const value=[,entry.row.name,entry.url,,new Proxy([], {get:(_,index)=>entry.params[paramNames[index]]})];
  return ()=>value;
}
function start(index,source,read){
  try{
    const args=read();
    if(!args||!args.every(value=>typeof value==='string'))return;
    const controller=new AbortController();
    const reply=fetchRequest(formatters[source](args),controller,false,location.origin+entry.url);
    /*work{*/work.starts++;/*}else{*//*}work*/held.set(index,{args,controller,reply});
  }catch{}
}
function pageExit(event){if(!event.persisted)retire();}
function retire(){
  removeEventListener('pagehide',pageExit);
  /*work{*/work.retired+=held.size;/*}else{*//*}work*/for(const pending of held.values())pending.controller.abort();
  held.clear();launchEntry=entry=null;
}
document.currentScript.exactLaunch={routeRows,paramNames,routePathname,urlEncode,encode,formatters,fetchRequest,retire,
  attach(){if(navigation.currentEntry!==launchEntry)retire();launchEntry=null;},
  routeURL(raw,external){if(external&&raw===address&&entry)return entry;return routeURL(raw,external);},
  /*work{*/work,/*}else{*//*}work*/take(index,request,forced,url){
    const pending=held.get(index);
    const matches=pending&&!forced&&url===entry?.url&&JSON.stringify(request.args)===JSON.stringify(pending.args);
    /*work{*/work.probes++;if(matches)work.promoted++;/*}else{*//*}work*/
    if(matches){held.delete(index);return pending;}
  }
};
addEventListener('pagehide',pageExit);
try{entry=routeURL(address,true);}catch{}
