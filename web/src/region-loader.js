/*region.data*/
/*press{*/const regionTarget=path=>{const p=path.split('/');return regionRows.find(([parts])=>parts/*fallback{*/?./*}else{*/./*}fallback*/length===p.length&&parts.every((s,i)=>s===null||s===decodeURIComponent(p[i])))/*fallback{*/||regionRows.at(-1)/*}else{*//*}fallback*/};
/*}else{*/const regionTarget=path=>{const p=path.split('/');return regionRows.find(([,pattern,missing])=>!missing&&pattern.split('/').length===p.length&&pattern.split('/').every((s,i)=>s.startsWith(':')||s===decodeURIComponent(p[i])))?.[0]||regionRows.find(r=>r[2])?.[0];};
/*}press*/const regionDoor=event=>{
  if(!r.isConnected||!event.canIntercept||event.hashChange||event.downloadRequest!==null||!['push','replace'].includes(event.navigationType))return;
  const a=event.sourceElement?.closest('a'),url=new URL(event.destination.url);
  if(/*press{*/a?.matches('[target],[download]')/*}else{*/url.origin!==location.origin||a&&(a.hasAttribute('target')||a.hasAttribute('download'))/*}press*/)return;
  const name=regionTarget(url.pathname);if(!name)return;
  let activate;
  event.intercept({focusReset:'manual',async precommitHandler(/*redirect{*/controller/*}else{*//*}redirect*/){
    const source=regionTarget(regionState.entry.split('?')[0]);
    const clickPath=/*press{*/name[1]/*}else{*/regionPaths[name]/*}press*/,sourcePath=/*press{*/source?.[1]/*}else{*/regionPaths[source]/*}press*/;
    const get=path=>fetch(path,{signal:event.signal}).then(response=>{
      if(!response.ok)throw Error('Region HTTP '+response.status);
      return response.text();
    });
    const clicked=get(clickPath),current=sourcePath===clickPath?clicked:get(sourcePath);
    const continuation=get(/*region.kernel*/);
    /*region.redirects*/
    const [kernel,...initial]=await Promise.all([continuation,clicked,current]);
    event.signal.throwIfAborted();
    const prepare=eval(kernel);
    if(typeof prepare!=='function')throw Error('Region response needs a callable continuation');
    /*redirect{*/const requests=new Map(),fetchCode=path=>{
      if(!requests.has(path))requests.set(path,get(path));
      return requests.get(path);
    };let install;
    for(;;){
      const slots=regionState.slots.slice();
      install=await prepare(r,regionState,url.pathname+url.search,initial,hints)(event.signal,fetchCode);
      if(slots.every((value,i)=>Object.is(value,regionState.slots[i])))break;
    }
    activate=install(controller);
    /*}else{*/activate=prepare(r,regionState,url.pathname+url.search,initial)(event.signal)();/*}redirect*/
    navigation.removeEventListener('navigate',regionDoor);
