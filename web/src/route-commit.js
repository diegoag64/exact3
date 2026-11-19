navigation.addEventListener('navigate',routeCapture);
{const router=current().router;if(router?.stack.at(-1)[2]===routeTop()[2])nav=/*tabs{*/routeShape(router)/*}else{*/router/*}tabs*/;}
/*native-pop{*/function routeTarget([id,,path]){
  /*kept{*/let saved;/*}else{*//*}kept*/const at=historyEntry().index,url=location.origin+path;
  /*kept{*/const entry=/*}else{*/return /*}kept*/navigation.entries().findLast(e=>{
    /*kept{*/const back=e.index<at&&e.url===url;
    if(saved&&!back)return false;
    /*}else{*//*}kept*/const state=/*kept{*/e.index===at?current():/*}else{*/e.index<at&&e.url===url&&/*}kept*/e.getState();
    /*kept{*/if(state?.scope!==routeScope||state.router?.stack.at(-1)[0]!==id)return false;
    saved??=state;return back;/*}else{*/return state?.scope===routeScope&&state.router?.stack.at(-1)[0]===id;/*}kept*/
  })/*kept{*/;
  return [entry,saved?.visitState]/*}else{*//*}kept*/;
}/*}else{*//*}native-pop*/
function routeCommit(/*visit{*/visit/*}else{*//*}visit*/){publishing++;try{if(publishing>1)return;if(published&&published.stack.at(-1)!==routeTop()&&(traversing===true||nav.stack.length<published.stack.length&&nav.tab===published.tab/*route.blur*/))routeFocus();const old=published?.stack||[],now=nav.stack,top=now.at(-1),prev=old.at(-1),url=top[2];
  const tabChanged=published?.tab!==nav.tab,changed=tabChanged||prev?.[0]!==top[0]||prev?.[2]!==url;
  /*native-pop{*/const target=!traversing&&!tabChanged&&changed&&now.length<old.length&&(pending||/*kept{*/(visit?.[0]===nav?visit[1]:routeTarget(top)[0])/*}else{*/routeTarget(top)/*}kept*/);
  if(target||pending&&!traversing&&!changed&&prev===top){
    /*visit-pop{*/routeDrafts.set(top,routeValues());
    /*}else{*//*}visit-pop*/if(!pending)routePop(target);
  }else /*}else{*//*}native-pop*/{stamp(
    (changed/*native-pop{*/||pending&&prev!==top/*}else{*//*}native-pop*/)&&(published&&!traversing||routeAddress()!==url)&&url,
    published&&!traversing&&(tabChanged||now.length>old.length&&old.every((e,i)=>e[0]===now[i][0])));/*native-pop{*/pending=null;/*}else{*//*}native-pop*/}
