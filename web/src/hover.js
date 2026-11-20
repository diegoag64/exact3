const hover=r._hover??={};
let retiredHover;
function retireHover(node){
  if(hover.hot?.node===node)retiredHover=hover.hot;
}
function releaseHover(){
  if(!retiredHover)return;
  hover.removed=retiredHover;
  retiredHover=hover.hot=null;
  hoverFrame();
}
function hoverLive(sample){return sample&&!sample.node._retired&&r.contains(sample.node);}
function hoverFrame(){
  if(hover.pending)return;
  hover.pending=true;
  requestAnimationFrame(()=>{
    hover.pending=false;
    if(!r.isConnected){hover.latest=hover.exit=hover.removed=hover.hot=null;return;}
    const removed=hover.removed;
    if(removed){
      hover.removed=null;
      removed.deliver({type:'pointerleave',target:removed.node,stopPropagation(){}});
    }else{
      const sample=hoverLive(hover.latest)?hover.latest:hoverLive(hover.exit)?hover.exit:null;
      hover.latest=hover.exit=null;
      if(sample){
        const old=hover.hot;
        hover.hot=sample.event.type==='pointerenter'?sample:null;
        const result=sample.deliver(sample.event);
        if(result==='CommitRefused'||result==='Dropped'||result==='OwnerGone')hover.hot=old;
      }
    }
    if(hover.removed||hover.latest)hoverFrame();
  });
}
function queueHover(node,deliver,event){
  if(node._retired||!r.contains(node))return;
  hover.latest={node,deliver,event};
  if(event.type==='pointerleave')hover.exit=hover.latest;
  hoverFrame();
}
