function routeArrive(visit){
  const entry=navigation.currentEntry;
  requestAnimationFrame(()=>{
    const active=document.activeElement;
    if(routeTop()!==visit||navigation.currentEntry!==entry||active?.isConnected&&!active.matches('body,[inert],[inert] *')/*arrival.overlay*/)return;
    const pane=/*arrival.pane*/;
    const heading=pane?.querySelector(':scope>header :is(h1,h2,h3,h4,h5,h6,[role=heading])');
    const node=routeVisible(heading)?heading:pane;
    if(routeVisible(node)){
      if(!node.hasAttribute('tabindex'))node.tabIndex=-1;
      node.focus({preventScroll:true});
    }
  });
}
