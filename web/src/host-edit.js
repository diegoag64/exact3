const hostStyleOwner={};
let hostStyleRevision=0,hostEditing=false,hostRetireStyles;
function hostBindStyle(node,site,suffix){
  const value=site===undefined?suffix:hostStyles[site]+suffix;
  node._hostStyleOwner=site===undefined?null:hostStyleOwner;
  node._hostStyleRevision=hostStyleRevision;
  node._hostStyleSuffix=suffix;
  if(node.getAttribute('style')!==value)node.setAttribute('style',value);
}
function hostOwnsStyle(node){
  return node._hostStyleOwner===hostStyleOwner&&r.contains(node);
}
function hostReturnStyle(node){
  if(!hostOwnsStyle(node)||node._hostStyleRevision===hostStyleRevision)return;
  const site=node.dataset.site;
  if(Object.hasOwn(hostStyles,site))hostBindStyle(node,site,node._hostStyleSuffix);
}
function hostObserveReturnedStyles(){
  const observer=new MutationObserver(records=>{
    for(const record of records)for(const node of record.addedNodes){
      if(node.nodeType!==1||!r.contains(node))continue;
      hostReturnStyle(node);
      if(node.firstElementChild)for(const child of node.querySelectorAll('[data-site]'))hostReturnStyle(child);
    }
  });
  observer.observe(r,{childList:true,subtree:true});
  const hide=event=>{if(!event.persisted)hostRetireStyles?.();};
  addEventListener('pagehide',hide);
  hostRetireStyles=()=>{
    observer.disconnect();
    removeEventListener('pagehide',hide);
    hostRetireStyles=undefined;
  };
}
function hostSetTokens(styles,sites){
  if(hidden)throw Error('The page has gone away; reopen it before editing');
  if(hostEditing)throw Error('Retry the style edit after the page presents');
  if(!Array.isArray(sites))throw Error('Invalid development sites; reopen the page');
  const changed=new Map();
  for(const [site,value]of Object.entries(styles)){
    if(!Object.hasOwn(hostStyles,site)||typeof value!=='string')throw Error('Invalid development style table; reopen the page');
    if(hostStyles[site]!==value)changed.set(site,value);
  }
  hostEditing=true;
  try{
    if(hostStamp===null){
      const opened=hostOpen(hostURL());
      if(opened.Err)throw Error(opened.Err.fix);
    }
    if(changed.size){
      for(const [site,value]of changed)hostStyles[site]=value;
      if(++hostStyleRevision===1&&typeof MutationObserver==='function')hostObserveReturnedStyles();
      const revision=hostApplied;
      const selector=changed.size>64?'[data-site]':Array.from(changed.keys(),site=>'[data-site="'+site+'"]').join(',');
      let applied=false;
      for(const node of r.querySelectorAll(selector)){
        if(!hostOwnsStyle(node)||node._hostStyleRevision===hostStyleRevision)continue;
        const value=changed.get(node.dataset.site);
        if(value===undefined)continue;
        node._hostStyleRevision=hostStyleRevision;
        node.setAttribute('style',value+node._hostStyleSuffix);
        applied=true;
      }
      if(applied&&hostApplied===revision)hostAdvance();
    }
    hostSites=sites;
  }finally{hostEditing=false;}
}
