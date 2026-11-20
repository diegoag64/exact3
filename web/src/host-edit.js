let hostReaders=[],hostMounted=new WeakMap(),hostEntries=new Set(),hostCredits=0,hostSweepLimit=0;
let hostForeign=false,hostReady=false,hostRebuild=false,hostPatching=false,hostFullStyle=false,hostSweep=hostEntries.values();
function hostCurrent(entry,node){
  return node?.isConnected&&r.contains(node)&&node.dataset.site===entry.site;
}
function hostDropStyle(entry,node){
  hostMounted.delete(node);
  hostEntries.delete(entry);
  hostReaders[entry.site].delete(entry);
}
function hostPruneStyle(){
  for(let i=Math.min(hostCredits,hostSweepLimit,hostEntries.size);i>0;i--){
    let entry=hostSweep.next().value;
    if(!entry){hostSweep=hostEntries.values();entry=hostSweep.next().value;}
    const node=entry.ref.deref();
    if(!hostCurrent(entry,node))hostDropStyle(entry,node);
  }
  hostCredits=0;
}
function hostRegisterStyle(node,site,suffix){
  if(site!==undefined)site=String(site);
  const old=hostMounted.get(node);
  if(old?.site===site){if(old)old.suffix=suffix;return;}
  if(old)hostDropStyle(old,node);
  if(site===undefined)return;
  if(!hostFullStyle){
    if(!hostCredits){hostSweepLimit=hostEntries.size;Promise.resolve().then(hostPruneStyle);}
    hostCredits+=2;
  }
  const entry={site,suffix,ref:new WeakRef(node)};
  hostMounted.set(node,entry);
  hostEntries.add(entry);
  (hostReaders[site]??=new Set()).add(entry);
}
function hostBindStyle(node,site,suffix){
  hostRegisterStyle(node,site,suffix);
  const value=site===undefined?suffix:hostStyles[site]+suffix;
  if(node.getAttribute('style')!==value)node.setAttribute('style',value);
}
const mountObserver=globalThis.MutationObserver?.prototype.takeRecords?new MutationObserver(()=>hostForeign=true):null;
function hostObserveStyles(){mountObserver?.observe(r,{subtree:true,childList:true,attributes:true,characterData:true});}
function hostPendingStyle(){if(!mountObserver||mountObserver.takeRecords().length>0)hostForeign=true;}
function hostStyleDirty(){
  if(hostReady&&!hostForeign)hostPendingStyle();
  return !hostReady||hostForeign;
}
function hostWrite(records,write){
  if(!mountObserver||!hostPatching)return write();
  mountObserver.takeRecords();
  write();
  if(mountObserver.takeRecords().length>records)hostForeign=true;
}
function hostRemove(node){
  if(node.nodeType!==1)return node.remove();
  hostWrite(1,()=>node.remove());
}
function hostPlace(parent,node,cursor){
  if(parent.physical||node.nodeType!==1||!node.parentNode)return parent.insertBefore(node,cursor);
  hostWrite(+r.contains(parent)+r.contains(node.parentNode),()=>parent.insertBefore(node,cursor));
}
function hostText(node,value){
  if(node.firstElementChild)hostWrite(+r.contains(node),()=>{node.textContent=value;});
  else node.textContent=value;
}
function hostStyleCommit(commit){
  return visit=>{
    if(hostPatching){hostForeign=true;const full=hostFullStyle;hostFullStyle=false;try{return commit(visit);}finally{hostFullStyle=full;}}
    hostFullStyle=hostRebuild;hostRebuild=false;
    if(hostFullStyle){
      hostReaders=[];hostMounted=new WeakMap();hostEntries=new Set();
      hostSweep=hostEntries.values();hostCredits=0;
      hostForeign=false;mountObserver?.takeRecords();
    }
    else hostPendingStyle();
    hostPatching=true;
    try{commit(visit);mountObserver?.takeRecords();hostReady=true;}
    catch(error){hostForeign=true;throw error;}
    finally{hostPatching=false;hostFullStyle=false;}
  };
}
function hostSetTokens(styles,sites){
  if(hidden)throw Error('The page has gone away; reopen it before editing');
  if(hostPatching)throw Error('Retry the style edit after the page presents');
  if(!Array.isArray(sites))throw Error('Invalid development sites; reopen the page');
  const changed=[];
  for(const [site,value]of Object.entries(styles)){
    if(!Object.hasOwn(hostStyles,site)||typeof value!=='string')throw Error('Invalid development style table; reopen the page');
    if(hostStyles[site]!==value)changed.push([site,value,hostStyles[site]]);
  }
  const revision=hostApplied;
  let applied=false;
  for(const [site,value]of changed)hostStyles[site]=value;
  if(hostStyleDirty()){
    const prior=prepared;
    try{prepared=view();hostRebuild=true;commitView();}
    catch(error){
      for(const [site,,value]of changed)hostStyles[site]=value;
      prepared=prior;hostForeign=true;throw error;
    }
    finally{hostRebuild=false;}
    applied=changed.some(([site])=>hostReaders[site]?.size);
  }else{
    for(const [site,value]of changed){
      const readers=hostReaders[site];
      if(!readers)continue;
      for(const entry of readers){
        const node=entry.ref.deref();
        if(!hostCurrent(entry,node)){hostDropStyle(entry,node);continue;}
        node.setAttribute('style',value+entry.suffix);
        applied=true;
      }
    }
    mountObserver.takeRecords();
  }
  hostSites=sites;
  if(applied&&hostApplied===revision)hostAdvance();
}
