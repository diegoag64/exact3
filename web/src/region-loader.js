/*region.data*/
const regionTarget=path=>{const p=path.split('/');return regionRows.find(([,pattern,missing])=>!missing&&pattern.split('/').length===p.length&&pattern.split('/').every((s,i)=>s.startsWith(':')||s===decodeURIComponent(p[i])))?.[0]||regionRows.find(r=>r[2])?.[0];};
const regionDoor=event=>{
  if(/*literal{*/regionNative||/*}else{*//*}literal*/!r.isConnected||!event.canIntercept||event.hashChange||event.downloadRequest!==null||!['push','replace'].includes(event.navigationType))return;
  const a=event.sourceElement?.closest('a'),url=new URL(event.destination.url);
  if(url.origin!==location.origin||a&&(a.hasAttribute('target')||a.hasAttribute('download')))return;
  const name=regionTarget(url.pathname);if(!name)return;
  let activate;
  event.intercept({focusReset:'manual',async precommitHandler(/*redirect{*/controller/*}else{*//*}redirect*/){
    /*literal{*/try{regionCheckEvaluation();/*}else{*//*}literal*/
    /*redirect{*/const source=regionTarget(regionState.entry.split('?')[0]);
    const clickPath=regionPaths[name],sourcePath=regionPaths[source];
    const get=path=>fetch(path,{signal:event.signal}).then(response=>{
      if(!response.ok)throw Error('Region HTTP '+response.status);
      return response.text();
    });
    const clicked=get(clickPath),current=sourcePath===clickPath?clicked:get(sourcePath);
    const continuation=get(/*region.kernel*/);
    /*}else{*/const requests={},get=path=>requests[path]??=fetch(path,{signal:event.signal}).then(x=>{if(/*literal{*/x.status===200/*}else{*/x.ok/*}literal*/)return x.text();throw Error('Region HTTP '+x.status)});
    /*}redirect*/
    /*redirect{*//*region.redirects*//*}else{*//*}redirect*/
    const [kernel,...initial]=await Promise.all(/*redirect{*/[continuation,clicked,current]/*}else{*/[get(/*region.kernel*/),/*literal{*/get(regionPaths.get(name)),get(regionPaths.get(regionTarget(regionState.entry.split('?')[0])))/*}else{*/get(regionPaths[name]),get(regionPaths[regionTarget(regionState.entry.split('?')[0])])/*}literal*/]/*}redirect*/);
    event.signal.throwIfAborted();
    /*redirect{*/const prepare=eval(kernel);
    if(typeof prepare!=='function')throw Error('Region response needs a callable continuation');
    const requests=new Map(),fetchCode=path=>{
      if(!requests.has(path))requests.set(path,get(path));
      return requests.get(path);
    };let install;
    for(;;){
      const slots=regionState.slots.slice();
      install=await prepare(r,regionState,url.pathname+url.search,initial/*region.hints*/)(event.signal,fetchCode);
      if(slots.every((value,i)=>Object.is(value,regionState.slots[i])))break;
    }
    activate=install(controller);
    /*}else{*/activate=eval(kernel)(r,regionState,url.pathname+url.search,initial,event.signal);/*}redirect*/
    /*literal{*/if(typeof activate!=='function')throw Error('Region response needs a callable activation');/*}else{*//*}literal*/
    navigation.removeEventListener('navigate',regionDoor);
    /*literal{*/}catch(error){regionFallback(event,error);}/*}else{*//*}literal*/
