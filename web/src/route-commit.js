navigation.addEventListener('navigate',routeCapture);
/*native-pop{*/function routeTarget([id,,path]){
  const at=historyEntry().index,url=location.origin+path;
  return navigation.entries().findLast(e=>{
    const state=e.index<at&&e.url===url&&e.getState();
    return state?.scope===routeScope&&state.router?.stack.at(-1)[0]===id;
  });
}/*}else{*//*}native-pop*/
function routeCommit(){publishing++;try{if(publishing>1)return;
  /*saved-router{*/if(published&&nav.next<published.next){const next=published.next;nav=/*tabs{*/routeShape({tabs:nav.tabs,tab:nav.tab,next})/*}else{*/{...nav,next}/*}tabs*/;}/*}else{*//*}saved-router*/
  if(published&&published.stack.at(-1)!==routeTop()&&(traversing===true||nav.stack.length<published.stack.length&&nav.tab===published.tab/*route.blur*/))routeFocus();const old=published?.stack||[],now=nav.stack,top=now.at(-1),prev=old.at(-1),url=top[2];
  const tabChanged=published?.tab!==nav.tab,changed=tabChanged||prev?.[0]!==top[0]||prev?.[2]!==url;
  /*native-pop{*/const target=!traversing&&!tabChanged&&changed&&now.length<old.length&&(pending||routeTarget(top));
  if(target||pending&&!traversing&&!changed&&prev===top){
    if(!pending)routePop(target);
  }else /*}else{*//*}native-pop*/{stamp(
    (changed/*native-pop{*/||pending&&prev!==top/*}else{*//*}native-pop*/)&&(published&&!traversing||routeAddress()!==url)&&url,
    published&&!traversing&&(tabChanged||now.length>old.length&&old.every((e,i)=>e[0]===now[i][0])));/*native-pop{*/pending=null;/*}else{*//*}native-pop*/}
