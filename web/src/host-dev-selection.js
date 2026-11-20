const hostSelectionPending=()=>hostStamp===null&&!hostAdoptionAgrees;
Object.assign(r.sessionHost,{
  inspectNode(number){
    if(hostSelectionPending())throw Error('The server children differ from the development rows; open the page first');
    const node=r.querySelectorAll('[data-site]')[number],entry=node&&hostSites[node.dataset.site];
    if(!entry)throw Error('No rendered development site for node '+number+'; inspect a mounted node');
    return {file:entry.file,site:entry.site};
  },
  selectionRevision:()=>({applied:hostApplied,presented:hostPresented}),
  selectionNode({target,site}){
    if(hostSelectionPending())return {Err:'not_mounted'};
    const nodes=r.querySelectorAll('[data-site]');
    const point=target?.point;
    const hit=point&&document.elementFromPoint(...point)?.closest('[data-site]');
    const visible=node=>{
      if(node.closest('[hidden],[inert]'))return false;
      if(getComputedStyle(node).visibility!=='visible')return false;
      for(let e=node;e&&e!==r;e=e.parentElement)if(getComputedStyle(e).display==='none')return false;
      return true;
    };
    const sameKeys=(left,right)=>left.length===right.length&&left.every((key,index)=>key===right[index]);
    const pick=(node,index)=>site?+node.dataset.site===site.site:
      point?node===hit:target.node!==undefined?index===target.node:node.dataset.testid===target.test_id;
    let found;
    for(let index=0;index<nodes.length;index++){
      const node=nodes[index];
      if(!pick(node,index)||!visible(node))continue;
      const [mount]=this.mounted([+node.dataset.site],[node]);
      if(site&&!sameKeys(mount.keys,site.keys))continue;
      if(found)return {Err:'ambiguous'};
      const entry=hostSites[mount.site];
      if(!entry)throw Error('No authored selection site; rebuild the development publication');
      found={node:{...mount,node:index},file:entry.file,site:entry.site};
    }
    if(!found)return {Err:'not_mounted'};
    if(!site){
      for(let index=0;index<nodes.length;index++){
        const node=nodes[index];
        if(index===found.node.node||+node.dataset.site!==found.node.site||!visible(node))continue;
        const [mount]=this.mounted([found.node.site],[node]);
        if(sameKeys(mount.keys,found.node.keys))return {Err:'ambiguous'};
      }
    }
    return {Ok:found};
  },
});
