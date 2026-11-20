const routeScrollFrames=new WeakMap(),routeScrollBranches=new WeakMap(),routeScrollNodes=new Map(),routeScrollActive=new Map();
let routeScrollAdded=[],routeScrollMount=0,routeScrollSelection;
function routeScrollAdd(node){
  if(routeScrollKinds.includes(parseInt(node.dataset.k?.slice(1))))routeScrollAdded.push(node);
}
function routeScrollMounted(){
  for(const node of routeScrollAdded){
    routeScrollNodes.set(node,++routeScrollMount);
    for(let parent=node;parent!==r;parent=parent.parentElement){
      let branch=routeScrollBranches.get(parent);
      if(!branch)routeScrollBranches.set(parent,branch=new Set());
      branch.add(node);
    }
  }
  routeScrollAdded=[];
}
function routeScrollDrop(removed){
  for(const root of removed){
    const branch=routeScrollBranches.get(root);
    if(!branch)continue;
    for(const node of branch){
      routeScrollNodes.delete(node);
      for(let parent=root.parentElement;parent!==r;parent=parent.parentElement)routeScrollBranches.get(parent)?.delete(node);
    }
  }
}
function routeScrollConfirm(tabChanged,visit){
  const previous=routeScrollActive.get(nav.tab);
  routeScrollSelection=tabChanged&&previous?.visit===visit?previous:undefined;
  if(!previous||previous.visit!==visit||previous.mount!==routeScrollMount)routeScrollActive.set(nav.tab,{visit,mount:routeScrollMount});
}
function* routeScrollReset(selection/*split-top{*/,skip/*}else{*//*}split-top*/){
  targets:for(const [node,mount] of routeScrollNodes){
    let owner;
    for(let parent=node;parent;parent=parent.parentElement){
      if(/*split-top{*/parent===skip||routeSplitHidden(parent)/*}else{*/parent.inert||parent.hidden/*}split-top*/)continue targets;
      owner??=routeScrollFrames.get(parent);
      if(parent===r)break;
    }
    if(owner!==selection.visit[0]||mount>selection.mount)yield node;
  }
}
