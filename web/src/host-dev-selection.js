const hostSelectionPending=()=>hostStamp===null&&!hostAdoptionAgrees;
const hostSelectionOwns=node=>node?._hostStyleOwner===hostStyleOwner;
const hostSameKeys=(left,right)=>left.length===right.length&&left.every((key,index)=>key===right[index]);
Object.assign(r.sessionHost,{
  readSelected(expected,property){
    if(hostSelectionPending())throw Error('The server children differ from the development rows; open the page first');
    const node=r.querySelectorAll('[data-site]')[expected.node];
    if(!hostSelectionOwns(node)||+node.dataset.site!==expected.site||
        !hostSameKeys(this.mounted([expected.site],[node])[0].keys,expected.keys))
      throw Error('The selected node changed while reading it; select a mounted declaration');
    if(property!==null)return {style_trace:this.styleTrace('node '+expected.node,property)};
    const entry=hostSites[expected.site];
    if(!entry)throw Error('No authored selection site; rebuild the development publication');
    return {inspected:hostInspectRange(entry)};
  },
  selectionRevision:()=>({applied:hostApplied,presented:hostPresented}),
  selectionNode({target,site}){
    if(hostSelectionPending())return {Err:'not_mounted'};
    const nodes=r.querySelectorAll('[data-site]');
    const point=target?.point;
    const hit=point&&document.elementFromPoint(...point)?.closest('[data-site]');
    if(hit&&!hostSelectionOwns(hit))return {Err:'foreign_publication'};
    const visible=node=>{
      if(node.closest('[hidden],[inert]'))return false;
      if(getComputedStyle(node).visibility!=='visible')return false;
      for(let e=node;e&&e!==r;e=e.parentElement)if(getComputedStyle(e).display==='none')return false;
      return true;
    };
    const entryFor=node=>hostSites[node.dataset.site];
    const range=entry=>({...entry.site.source,file:entry.file});
    const at=(entry,place)=>entry?.file===place.file
      &&entry.site.source.start===place.start&&entry.site.source.end===place.end;
    const mounted=(node,index)=>({...this.mounted([+node.dataset.site],[node])[0],node:index});
    let place=site&&hostUnshiftPlace(site.place),keys=site?.keys;
    if(!site){
      const pick=(node,index)=>point?node===hit:
        target.node!==undefined?index===target.node:node.dataset.testid===target.test_id;
      let candidate,foreign=false;
      for(let index=0;index<nodes.length;index++){
        const node=nodes[index];
        if(!pick(node,index)||!visible(node))continue;
        if(!hostSelectionOwns(node)){foreign=true;continue;}
        if(candidate)return {Err:'ambiguous'};
        const entry=entryFor(node);
        if(!entry)throw Error('No authored selection site; rebuild the development publication');
        candidate=mounted(node,index);
        place=range(entry);
        keys=candidate.keys;
      }
      if(!candidate)return {Err:foreign?'foreign_publication':'not_mounted'};
    }
    const candidates=new Map();
    for(let index=0;index<nodes.length;index++){
      const node=nodes[index];
      if(!hostSelectionOwns(node)||!at(entryFor(node),place)||!visible(node))continue;
      const mount=mounted(node,index);
      if(hostSameKeys(mount.keys,keys))candidates.set(node,mount);
    }
    let found;
    for(const [node,mount] of candidates){
      let parent=node.parentElement;
      while(parent&&parent!==r&&!candidates.has(parent))parent=parent.parentElement;
      if(candidates.has(parent))continue;
      if(found)return {Err:'ambiguous'};
      found={node:mount,...hostInspectRange(entryFor(node))};
    }
    return found?{Ok:found}:{Err:'not_mounted'};
  },
});
