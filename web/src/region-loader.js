/*region.data*/
const regionTarget=path=>{const p=path.split('/');return regionRows.find(([,pattern,missing])=>!missing&&pattern.split('/').length===p.length&&pattern.split('/').every((s,i)=>s.startsWith(':')||s===decodeURIComponent(p[i])))?.[0]||regionRows.find(r=>r[2])?.[0];};
const regionDoor=event=>{
  if(/*literal{*/regionState.native||/*}else{*//*}literal*/document.readyState=='loading'||!r.isConnected||!event.canIntercept||event.hashChange||event.downloadRequest!==null||!['push','replace'].includes(event.navigationType))return;
  const a=event.sourceElement?.closest('a'),url=new URL(event.destination.url);
  if(url.origin!==location.origin||a&&(a.hasAttribute('target')||a.hasAttribute('download')))return;
  const name=regionTarget(url.pathname);if(!name)return;
  let activate;
  event.intercept({focusReset:'manual',async precommitHandler(/*redirect{*/controller/*}else{*//*}redirect*/){
    /*literal{*/try{/*}else{*//*}literal*/
    /*redirect{*/const source=regionTarget(regionState.entry.split('?')[0]);
    const clickPath=regionPaths[name],sourcePath=regionPaths[source];
    const get=path=>import(path);
    const clicked=get(clickPath),current=sourcePath===clickPath?clicked:get(sourcePath);
    const continuation=get(/*region.kernel*/);
    /*}else{*/const get=path=>import(path);
    /*}redirect*/
    /*redirect{*//*region.redirects*//*}else{*//*}redirect*/
    const [kernel,...initial]=await Promise.all(/*redirect{*/[continuation,clicked,current]/*}else{*/[get(/*region.kernel*/),/*literal{*/get(regionPaths.get(name)),get(regionPaths.get(regionTarget(regionState.entry.split('?')[0])))/*}else{*/get(regionPaths[name]),get(regionPaths[regionTarget(regionState.entry.split('?')[0])])/*}literal*/]/*}redirect*/);
    event.signal.throwIfAborted();
    /*redirect{*/const prepare=kernel.default;
    const requests=new Map(),fetchCode=path=>{
      if(!requests.has(path))requests.set(path,get(path));
      return requests.get(path);
    };let install;
    for(;;){
      const slots=regionState.slots.slice();
      install=await prepare({r,regionState,destination:url.pathname+url.search,regionInitial:initial/*region.hints*/})(event.signal,fetchCode);
      if(slots.every((value,i)=>Object.is(value,regionState.slots[i])))break;
    }
    activate=install(controller);
    /*}else{*/activate=kernel.default({r,regionState,destination:url.pathname+url.search,regionInitial:initial,signal:event.signal/*literal{*/,regionFallback/*}else{*//*}literal*/});/*}redirect*/
    navigation.removeEventListener('navigate',regionDoor);
    /*literal{*/}catch(error){regionFallback(event,error);}/*}else{*//*}literal*/
