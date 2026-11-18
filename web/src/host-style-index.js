let hostNodes,hostNamed,hostNumbers,hostStyleVisits=0,hostIndexVisits=0,hostMutationVisits=0;
function hostIndex(){
  hostNodes=[...r.querySelectorAll('[data-site]')];hostIndexVisits+=hostNodes.length;hostNamed=new Map();hostNumbers=new WeakMap();
  hostNodes.forEach((node,index)=>{hostIndexVisits++;hostNumbers.set(node,index);if(!hostNamed.has(node.dataset.testid))hostNamed.set(node.dataset.testid,node);});
}
function hostChanged(records){
  let changed=false;
  for(const record of records){
    hostMutationVisits++;
    if(record.type==='attributes')changed||=record.oldValue!==record.target.getAttribute(record.attributeName);
    else for(const node of [...record.addedNodes,...record.removedNodes]){hostMutationVisits++;changed||=node.nodeType===1;}
  }
  if(changed)hostIndex();
}
const hostMutations=typeof MutationObserver==='function'?new MutationObserver(hostChanged):null;
if(hostMutations){
  hostMutations.observe(r,{subtree:true,childList:true,attributes:true,attributeOldValue:true,attributeFilter:['data-site','data-testid']});
  hostIndex();
  const commit=commitView;
  commitView=(...args)=>{commit(...args);hostChanged(hostMutations.takeRecords());};
}
Object.assign(r.sessionHost,{
  styleVisits:()=>hostStyleVisits,
  styleIndexVisits:()=>hostIndexVisits,
  styleMutationVisits:()=>hostMutationVisits
});
function hostOmittedTrace(n,property,trace){
  const {origin}=trace[0];
  if(origin.kind!=='default')return trace;
  const omitted=hostSites[n.dataset.site]?.origins.omitted?.[property];
  if(!omitted)return trace;
  if(omitted.refused)throw Error(omitted.refused);
  for(const key of ['applying','alias','declaration']){
    hostStyleVisits++;
    const range=omitted.record?.[key];
    if(!range?.file||!(range.start<range.end))throw Error('Invalid omitted chain; rebuild development sites');
  }
  trace[0].origin={kind:'omitted',record:omitted.record,default:origin};
  return trace;
}
