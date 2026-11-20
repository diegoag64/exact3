let routeSplitPane, routeSplitShown=false, routeSplitProject;
/*split-modal{*/const routeSplitModals=new Map();let routeSplitBlocked=false;
function routeSplitModal(){
  const selected=new Set(nav.stack.slice(1).map(visit=>String(visit[0])));
  let blocked=false;
  for(const [node,visit]of routeSplitModals){
    if(!node.isConnected)routeSplitModals.delete(node);
    else if(selected.has(visit))blocked=true;
  }
  return blocked;
}
/*}else{*//*}split-modal*/
/*split-reading{*/let routeSplitMeasuring=false;/*}else{*//*}split-reading*/
/*split-position{*/let routeSplitActive,routeSplitRetained;
function routeSplitKeep(pane){
  routeSplitRetained=pane===routeSplitActive?pane:undefined;
  routeSplitActive=pane;
}
/*}else{*//*}split-position*/
function routeSplitRoot(key){return String(nav.stack[0][0])===key;}
function routeSplitRemember(node,row){
  /*split-modal{*/const modal=row.attrs['data-route-modal'];
  if(modal!==undefined)routeSplitModals.set(node,modal);/*}else{*//*}split-modal*/
  /*split-reading{*/if(routeSplitMeasuring)$work.splitRows=($work.splitRows||0)+1;/*}else{*//*}split-reading*/
  if(row.split){
    routeSplitPane=node;
    routeSplitProject=row.splitProject;
  }else if(routeSplitPane===node){
    routeSplitPane=undefined;
  }
}
function routeSplitInert(pane,next){
  if(pane.inert===next)return;
  pane.inert=next;
  /*split-control{*/if(next)controlInside(pane,controlEnd);/*}else{*//*}split-control*/
}
function routeSplitCommit(){
  const pane=routeSplitPane;
  /*split-modal{*/const modal=routeSplitModal();/*}else{*//*}split-modal*/
  if(!pane?.isConnected){
    routeSplitPane=routeSplitProject=undefined;
    routeSplitShown=false;
    /*split-position{*/routeSplitKeep(undefined);/*}else{*//*}split-position*/
    return;
  }
  const top=pane.dataset.routeTop==='true';
  routeSplitShown=top||routeSplitMedia.matches;
  /*split-position{*/routeSplitKeep(routeSplitShown?pane:undefined);/*}else{*//*}split-position*/
  /*split-modal{*/routeSplitBlocked=!top&&modal;/*}else{*//*}split-modal*/
  routeSplitInert(pane,!routeSplitShown/*split-modal{*/||routeSplitBlocked/*}else{*//*}split-modal*/);
}
function routeSplitView(key,shown,read){
  /*split-scopes{*/const id='split|'+key,owner=routeSeen;
  let current=scopeCapture(id,()=>read(shown));
  return {children:current.value,splitProject:()=>{
    const previous=routeSeen;
    routeSeen=scopeNew();
    let next;
    try{next=scopeCapture(id,()=>read(true));}finally{routeSeen=previous;}
    scopeRetire(current.scope,next.scope);
    owner.children.set(id,next.scope);
    current=next;
    return next.value;
  }};/*}else{*/return {children:read(shown),splitProject:()=>read(true)};/*}split-scopes*/
}
routeSplitMedia.addEventListener('change',({matches})=>{
  const pane=routeSplitPane;
  if(!pane?.isConnected||pane.dataset.routeTop==='true'||matches===routeSplitShown)return;
  /*split-position{*/routeScrollResize(()=>{/*}else{*//*}split-position*/
  if(matches&&routeSplitProject){
    /*split-reading{*/$work.splitRegions=($work.splitRegions||0)+1;
    routeSplitMeasuring=true;
    try{/*}else{*//*}split-reading*/
    patch(pane,routeSplitProject());
    /*split-reading{*/}finally{routeSplitMeasuring=false;}/*}else{*//*}split-reading*/
    /*split-scroll{*/routeScrollMounted();/*}else{*//*}split-scroll*/
  }
  routeSplitShown=matches;
  /*split-position{*/routeSplitKeep(matches?pane:undefined);if(!matches)routeScrollFinishList(pane);/*}else{*//*}split-position*/
  routeSplitInert(pane,!matches/*split-modal{*/||routeSplitBlocked/*}else{*//*}split-modal*/);
  /*split-position{*/});/*}else{*//*}split-position*/
});
/*split-position{*/function routeSplitCovered(node){
  return node.dataset.routeTop==='false'&&(node!==routeSplitPane||!routeSplitShown);
}
function routeSplitHidden(node){
  if(node.hidden)return true;
  if(node.dataset.routeTop==='false')return routeSplitCovered(node);
  return node.inert;
}
/*}else{*//*}split-position*/
