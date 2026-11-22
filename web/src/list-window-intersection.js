function windowObserveIntersection(node,run){
  queueMicrotask(()=>{
    if(!r.contains(node))return;
    let root=node.parentElement;
    for(;root&&root!==r;root=root.parentElement){
      const state=windowLists.get(root);
      if(state&&state.port!==root)continue;
      const {overflowX,overflowY}=getComputedStyle(root);
      if(/auto|scroll|hidden/.test(overflowX)||/auto|scroll|hidden/.test(overflowY))break;
    }
    if(root===r||root===document.scrollingElement)root=null;
    const observer=new IntersectionObserver(([entry])=>{
      if(r.contains(node)&&node._windowIntersection===observer)
        run({isIntersecting:entry.isIntersecting,intersectionRatio:entry.intersectionRatio,stopPropagation(){},preventDefault(){}});
    },{root});
    node._windowIntersection=observer;
    observer.observe(node);
  });
}
