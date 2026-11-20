const hostReaders=Object.create(null),hostMounted=new WeakMap(),hostEntries=new Set();
let hostSweep=hostEntries.values(),hostCredits=0,hostSweepLimit=0;
function hostCurrent(entry,node){
  return node?.isConnected&&r.contains(node)&&node.dataset.site===entry.site;
}
function hostDropStyle(entry,node){
  if(node)hostMounted.delete(node);
  hostEntries.delete(entry);
  const readers=hostReaders[entry.site];
  readers.delete(entry);
  if(!readers.size)delete hostReaders[entry.site];
}
function hostPruneStyle(){
  const count=Math.min(hostCredits,hostSweepLimit,hostEntries.size);
  hostCredits=0;
  for(let i=0;i<count;i++){
    let next=hostSweep.next();
    if(next.done){hostSweep=hostEntries.values();next=hostSweep.next();}
    if(next.done)break;
    const entry=next.value,node=entry.ref.deref();
    if(!hostCurrent(entry,node))hostDropStyle(entry,node);
  }
}
function hostRegisterStyle(node,site,suffix){
  if(site!==undefined)site=String(site);
  const old=hostMounted.get(node);
  if(old?.site===site){if(old)old.suffix=suffix;return;}
  if(old)hostDropStyle(old,node);
  if(site===undefined)return;
  // Check earlier registrations after the patch has mounted its newly made subtree.
  if(!hostCredits){hostSweepLimit=hostEntries.size;Promise.resolve().then(hostPruneStyle);}
  hostCredits+=2;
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
function hostAdoptStyle(node,site,suffix){
  if(site===undefined)return;
  node.setAttribute('data-site',site);
  hostRegisterStyle(node,site,suffix);
}
function hostAdoptStyleClone(node){
  if(hostMounted.has(node)||!node.hasAttribute('data-k'))return;
  const site=node.dataset.site,prefix=hostStyles[site];
  if(typeof prefix!=='string')return;
  const style=node.getAttribute('style')??'';
  if(style.startsWith(prefix))hostRegisterStyle(node,site,style.slice(prefix.length));
}
function hostAddedStyle(records){
  for(const record of records)for(const node of record.addedNodes){
    if(node.nodeType!==1||hostMounted.has(node)||!node.isConnected||!r.contains(node))continue;
    hostAdoptStyleClone(node);
    for(const child of node.querySelectorAll('[data-site][data-k]'))hostAdoptStyleClone(child);
  }
}
const hostStyleObserver=typeof MutationObserver==='function'?new MutationObserver(hostAddedStyle):null;
hostStyleObserver?.observe(r,{childList:true,subtree:true});
function hostSetTokens(styles,sites){
  if(hidden)throw Error('The page has gone away; reopen it before editing');
  if(!Array.isArray(sites))throw Error('Invalid development sites; reopen the page');
  const changed=[];
  for(const [site,value]of Object.entries(styles)){
    if(!Object.hasOwn(hostStyles,site)||typeof value!=='string')throw Error('Invalid development style table; reopen the page');
    if(hostStyles[site]!==value)changed.push([site,value]);
  }
  if(changed.length&&hostStyleObserver)hostAddedStyle(hostStyleObserver.takeRecords());
  hostSites=sites;
  let applied=false;
  for(const [site,value]of changed){
    hostStyles[site]=value;
    const readers=hostReaders[site];
    if(!readers)continue;
    for(const entry of readers){
      const node=entry.ref.deref();
      if(!hostCurrent(entry,node)){hostDropStyle(entry,node);continue;}
      node.setAttribute('style',value+entry.suffix);
      applied=true;
    }
  }
  if(applied)hostAdvance();
}
