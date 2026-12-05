/*region.data*/
const regionNode=()=>({l:new Map,p:null,r:-1}),regionRoot=regionNode();let regionMissing;for(let i=0;i<regionRows.length;i++){const [name,pattern,missing]=regionRows[i];if(missing){regionMissing??=name;continue;}let n=regionRoot;for(const s of pattern.split('/'))n=s.startsWith(':')?n.p??=regionNode():n.l.get(s)??n.l.set(s,regionNode()).get(s);if(n.r<0)n.r=i;}
const regionTarget=path=>{const p=path.split('/');let best=-1;const walk=(n,i)=>{if(i===p.length){if(n.r>=0&&(best<0||n.r<best))best=n.r;return;}if(n.p)walk(n.p,i+1);const c=n.l.size&&n.l.get(decodeURIComponent(p[i]));if(c)walk(c,i+1);};try{walk(regionRoot,0);}catch{return regionRows.find(([,pattern,missing])=>!missing&&pattern.split('/').length===p.length&&pattern.split('/').every((s,i)=>s.startsWith(':')||s===decodeURIComponent(p[i])))?.[0]||regionMissing;}return regionRows[best]?.[0]||regionMissing;};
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
    const get=/*integrity{*/loadRegion/*}else{*/path=>import(path)/*}integrity*/;
    const clicked=get(clickPath),current=sourcePath===clickPath?clicked:get(sourcePath);
    const continuation=get(/*region.kernel*/);
    /*}else{*/const get=/*integrity{*/loadRegion/*}else{*/path=>import(path)/*}integrity*/;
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
