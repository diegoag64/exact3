navigation.addEventListener('navigate',()=>routeCapture());
/*tabs{*/if(current().router?.stack.at(-1)[2]===routeTop()[2])nav=routeShape(current().router);/*}else{*/if(current().router?.stack.at(-1)[2]===routeTop()[2])nav=current().router;/*}tabs*/
/*visit{*/function routeTarget([id,,path]){
  let state;
  const at=navigation.currentEntry.index,url=location.origin+path;
  const entry=navigation.entries().findLast(e=>{
    const back=e.index<at&&e.url===url;
    if(state&&!back)return false;
    const s=e.getState();
    if(s?.scope!==routeScope||s.router?.stack.at(-1)[0]!==id)return false;
    state??=s;
    return back;
  });
  return [entry?.key,state?.visitState];
}
/*}else{*/function routeTarget([id,,path]){
  let state;
  const at=navigation.currentEntry.index,url=location.origin+path;
  const entry=navigation.entries().findLast(e=>e.index<at&&e.url===url
    &&(state=e.getState())?.scope===routeScope&&state.router?.stack.at(-1)[0]===id);
  return entry&&{key:entry.key,state};
}
/*}visit*/function routeCommit(){publishing++;try{if(publishing>1)return;if(published&&published.stack.at(-1)!==routeTop()&&(traversing===true||nav.stack.length<published.stack.length&&nav.tab===published.tab/*route.blur*/))routeFocus();const old=published?.stack||[],now=nav.stack,top=now.at(-1),prev=old.at(-1),url=top[2];
  const tabChanged=published?.tab!==nav.tab,changed=tabChanged||prev?.[0]!==top[0]||prev?.[2]!==url,target=!traversing&&!tabChanged&&changed&&now.length<old.length&&routeTarget(top);
  if(target){pending=target.key;navigation.traverseTo(target.key);}
  else {if(changed&&(published&&!traversing||location.pathname+location.search!==url))history[published&&!traversing&&(tabChanged||now.length>old.length&&old.every((e,i)=>e[0]===now[i][0]))?'pushState':'replaceState'](null,'',url);stamp();}
