{
/*region.data*/
const target=/*aliases{*/path=>{const p=path.split('/');const m=/*}else{*//*fallback{*/path=>{const p=path.split('/');return /*}else{*/(path,p=path.split('/'))=>/*}fallback*//*}aliases*/rows.find(([parts])=>parts/*fallback{*/?./*}else{*/./*}fallback*/length===p.length&&parts.every((s,i)=>s===null||s===decodeURIComponent(p[i])))/*fallback{*/||rows.at(-1)/*}else{*//*}fallback*//*aliases{*/;return rows[m?.[1]]||m}/*}else{*//*fallback{*/}/*}else{*//*}fallback*//*}aliases*/;
const read=async(path,signal,c)=>{
  if(c?.text){
    signal.addEventListener('abort',()=>{c.text=0;c.abort()});
    try{const x=await c.text;if(typeof eval(x)=='function')return x}catch{}
    c.text=0;/*literal{*/signal.throwIfAborted();/*}else{*//*}literal*/
  }
  const x=await fetch(path,{signal});
  if(/*literal{*/x.status===200/*}else{*/x.ok/*}literal*/)return x.text();
  throw Error('Region HTTP '+x.status);
};
const door=e=>{
  if(/*literal{*/regionNative||/*}else{*//*}literal*/!r.isConnected||!e.canIntercept||e.hashChange||e.downloadRequest!==null||!['push','replace'].includes(e.navigationType))return;
  const a=e.sourceElement?.closest('a'),url=new URL(e.destination.url);
  if(a?.matches('[target],[download]'))return;
  const name=target(url.pathname);if(!name)return;
  e.intercept({focusReset:'manual',async precommitHandler(/*redirect{*/controller/*}else{*/c/*}redirect*/){
    /*literal{*/try{regionCheckEvaluation();/*}else{*//*}literal*/
    /*redirect{*/const get=path=>read(path,e.signal,rows[path]);
    const source=rows[/*region.source*/],clickPath=name[1],sourcePath=source[1];
    const clicked=get(clickPath),current=sourcePath===clickPath?clicked:get(sourcePath);
    const continuation=get(/*region.kernel*/);
    /*}else{*//*single{*//*}else{*/const reads={},get=([,path,c])=>reads[path]??=read(path,e.signal,c);
    /*}single*//*}redirect*/
    /*redirect{*//*region.redirects*//*}else{*//*}redirect*/
    const /*single{*/[kernel,text]/*}else{*/[kernel,...initial]/*}single*/=await Promise.all(/*redirect{*/[continuation,clicked,current]/*}else{*//*single{*/[read(/*region.kernel*/,e.signal),read(name[1],e.signal,name[2])]/*}else{*/[get([,/*region.kernel*/]),get(name),get(rows[/*region.source*/])]/*}single*//*}redirect*/);
    /*single{*/const initial=[text,text];/*}else{*//*}single*/
    e.signal.throwIfAborted();
    /*redirect{*/const prepare=eval(kernel);
    if(typeof prepare!=='function')throw Error('Region response needs a callable continuation');
    const requests=new Map(),fetchCode=path=>{
      if(!requests.has(path))requests.set(path,get(path));
      return requests.get(path);
    };let install;
    for(;;){
      const slots=regionState.slots.slice();
      install=await prepare(r,regionState,url.pathname+url.search,initial/*region.hints*/)(e.signal,fetchCode);
      if(slots.every((value,i)=>Object.is(value,regionState.slots[i])))break;
    }
    controller.addHandler(install(controller));
    /*}else{*//*literal{*/const activate=eval(kernel)(r,regionState,url.pathname+url.search,initial,e.signal);
    if(typeof activate!=='function')throw Error('Region response needs a callable activation');
    c.addHandler(()=>{try{activate();}catch(error){regionFallback(e,error);}});/*}else{*/c.addHandler(eval(kernel)(r,regionState,url.pathname+url.search,initial,e.signal));/*}literal*//*}redirect*/
    press('removeEventListener');/*redirect{*/rows=[]/*}else{*/rows.length=0/*}redirect*/
    /*literal{*/}catch(error){regionFallback(e,error);}/*}else{*//*}literal*/
}});};
const warm=e=>{if(!e.isTrusted||e.key!='Enter'&&e.button!=0||navigator.connection?.saveData)return;try{const a=e.target.closest('a');if(a?.origin!==location.origin||a.closest('[hidden]')||!a.checkVisibility())return;const name=target(a.pathname);/*redirect{*/const path=name?.[1];if(!path||rows[path]?.text)return;const c=rows[path]=new AbortController;/*}else{*/if(!name||name[2]?.text)return;const c=name[2]=new AbortController;/*}redirect*/c.text=read(name[1],c.signal).catch(()=>c.text=0)}catch{}};
const press=m=>{navigation[m]('navigate',door);r[m]('keydown',warm);r[m]('pointerdown',warm)};press('addEventListener');
}
