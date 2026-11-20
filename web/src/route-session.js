/*tabs{*/function routeShape(value){return Object.defineProperties(value,{stack:{get(){return this.tabs.find(t=>t[0]===this.tab)?.[1]||[];},set(v){this.tabs.find(t=>t[0]===this.tab)[1]=v;},enumerable:true},0:{get(){return this.tab;}},1:{get(){return this.tabs;}},2:{get(){return this.next;}}});}
/*}else{*/const routeRoot=routeRows.find(r=>!r.notfound&&r.parent===null);/*}tabs*/
const routeTop=()=>nav.stack.at(-1);
function routeMove(op,current,raw,d,arrival){
  routeCapture();
  const out=/*tabs{*/routeShape({tabs:current.tabs.map(t=>[...t]),tab:current.tab,next:current.next})/*}else{*/{...current}/*}tabs*/;
  if(arrival){
    /*tabs{*/if(out.tabs.some(t=>t[0]===arrival.tab))out.tab=arrival.tab;/*}else{*//*}tabs*/
    const id=arrival.stack.at(-1)[0],index=out.stack.findLastIndex(e=>e[0]===id&&e[2]===raw);
    if(index>=0){out.stack=out.stack.slice(0,index+1);return out;}
  }
  const mint=(row,url,params/*tabs{*/,tab=out.tab/*}else{*//*}tabs*/)=>[out.next++,row.name,url,/*tabs{*/tab/*}else{*/routeRoot.name/*}tabs*/,/*path-params{*/paramNames.map(n=>params?.[n]||'')/*}else{*/[]/*}path-params*/,''];
  /*tabs{*/
  /*select{*/if(op==='select'){const tab=out.tabs.find(t=>t[0]===raw);if(!tab)throw Error('select needs a declared tab');if(out.tab===raw)tab[1]=tab[1].slice(0,1);out.tab=raw;return out;}/*}else{*//*}select*/
  /*back{*/if(op==='back'){out.stack=out.stack.slice(0,Math.max(1,out.stack.length-1));return out;}/*}else{*//*}back*/
  d??=routeURL(raw);let root=/*fallback{*/d.row.notfound?routeRows.find(r=>!r.notfound&&r.parent===null):/*}else{*//*}fallback*/d.row;while(root.parent!==null)root=routeRows[root.parent];
  if(!out.tabs.length)for(const row of routeRows.filter(r=>!r.notfound&&r.parent===null)){const selected=d.row===row;out.tabs.push([row.name,[mint(row,selected?d.url:routePathname(row),selected?d.params:null,row.name)]]);}
  if(op==='open'){out.tab=root.name;}
  if(op==='go'&&!out.stack.some(e=>e[2]===d.url)){const tab=out.tabs.find(t=>t[0]!==out.tab&&t[1].at(-1)?.[2]===d.url);if(tab){out.tab=tab[0];return out;}}
  /*fallback{*/const routeRoot=root;/*}else{*//*}fallback*//*}else{*/d??=routeURL(raw);/*}tabs*/
  if(op==='open'||!out.stack.length){
    const chain=[d],stack=out.stack;
    for(let row=/*fallback{*/d.row.notfound?routeRoot:/*}else{*//*}fallback*/routeRows[d.row.parent];row;row=routeRows[row.parent])
      chain.push(/*ancestor{*/routeAncestor(row,d.params)/*}else{*/{row,params:Object.create(null),url:routePathname(row)}/*}ancestor*/);
    out.stack=chain.reverse().map(({row,params,url},i)=>stack[i]?.[2]===url?stack[i]:mint(row,url,params));
  }
  /*replace{*/else if(op==='replace'){
    const stack=out.stack.slice(),last=stack.length-1,old=stack[last];
    if(last===0&&old[1]!==d.row.name)throw Error('replace cannot change the root route');
    stack[last]=[old[0],d.row.name,d.url,old[3],/*path-params{*/paramNames.map(n=>d.params[n]||'')/*}else{*/[]/*}path-params*/,''];
    out.stack=stack;
  }/*}else{*//*}replace*/
  else {const found=op==='go'?out.stack.findLastIndex(e=>e[2]===d.url):-1;if(found>=0)out.stack=out.stack.slice(0,found+1);else if(out.stack.at(-1)[2]!==d.url)out.stack=[...out.stack,mint(d.row,d.url,d.params)];}
  return out;}
/*ancestor{*/function routeAncestor(row,leaf){
  const params=Object.create(null);
  const url='/'+(row.spell||row.parts).map(p=>{
    if(!p.startsWith(':'))return p;
    const name=p.slice(1);
    return urlEncode(params[name]=leaf[name]);
  }).join('/');
  return {row,params,url};
}/*}else{*//*}ancestor*/
/*development{*/let routeEntry;/*}else{*//*}development*/
let nav,published,traversing,publishing=0/*native-pop{*/,entry,pending;const requests=new Map()/*}else{*//*}native-pop*/;
let record,writing/*route-scroll{*/,foreign/*}else{*//*}route-scroll*/;
/*kept{*/const routeValues=()=>/*private-visit{*/visitRecord()/*}else{*/read()/*}private-visit*/;
/*}else{*//*}kept*//*visit-pop{*/const routeDrafts=new WeakMap();
/*}else{*//*}visit-pop*/const historyEntry=()=>navigation.currentEntry,current=()=>record??=readRecord();
function readRecord(){
  const state=historyEntry().getState();
  if(!state)return {};
  if(typeof state.scope==='string'&&state.scope.startsWith(scopeKey))return state;
  /*route-scroll{*/if(!published&&!location.hash)foreign=true;/*}else{*//*}route-scroll*/
  for(const field of ['scope','router','visitState','focus','focusVisit','focusFrame','scroll'])delete state[field];
  return state;
}
function writeRecord(fields){
  const previous=published?(record=readRecord()):current(),state={/*cold-continuation{*/scope:routeScope,/*}else{*//*}cold-continuation*/...previous,...fields};
  /*kept{*//*}else{*/if(fields.router)delete state.visitState;/*}kept*/
  writing=true;
  try{navigation.updateCurrentEntry({state});if(record===previous)record=state;}finally{writing=false;}
}
/*startup-scrollers{*/const routeAddress=()=>location.pathname+location.search;
const routeScope=current().scope||scopeKey+crypto.randomUUID();
/*}else{*/const routeScope=current().scope||scopeKey+crypto.randomUUID(),routeAddress=()=>location.pathname+location.search;/*}startup-scrollers*/
function stamp(url,push){
  if(url){history[push?'pushState':'replaceState'](null,'',url);record=null;}
  /*kept{*/const values=routeValues();
  /*}else{*//*}kept*//*stamp-skip{*/if(!url&&published&&current().router===nav/*kept{*/&&values.every((v,i)=>(v===null||typeof v!=='object')&&Object.is(v,current().visitState[i]))/*}else{*/&&!('visitState' in current())/*}kept*/)return;
  /*}else{*//*}stamp-skip*/writeRecord({scope:routeScope,router:nav/*kept{*/,visitState:structuredClone(values)/*}else{*//*}kept*/});
  /*visit-pop{*/routeDrafts.delete(routeTop());
  /*}else{*//*}visit-pop*//*development{*/routeRetire(nav);
  /*}else{*//*}development*/}
try{
  const d=routeURL(/*cold-continuation{*/location.pathname+location.search+location.hash/*}else{*/routeAddress()+location.hash/*}cold-continuation*/,true)/*startup-scrollers{*/;/*}else{*/,router=record.router;/*}startup-scrollers*/
  /*development{*/routeEntry={status:d.row.notfound?404:200,url:d.url};/*}else{*//*}development*/
  /*startup-scrollers{*/nav=record.router?.stack.at(-1)?.[2]!==d.url
    ?routeMove('open',/*tabs{*/{tabs:[],next:0}/*}else{*/{stack:[],next:0}/*}tabs*/,d.url,d)
    :/*tabs{*/routeShape(record.router)/*}else{*/record.router/*}tabs*/;/*}else{*/
  nav=router?.stack.at(-1)[2]===d.url
    ?/*tabs{*/routeShape(router)/*}else{*/router/*}tabs*/
    :routeMove('open',/*tabs{*/{tabs:[],next:0}/*}else{*/{stack:[],next:0}/*}tabs*/,d.url,d);/*}startup-scrollers*/
}catch(refusal){
  /*development{*/r.routeCheck={entry:{status:refusal.reason==='UnknownRoute'?404:400,refusal}};/*}else{*//*}development*/
  r.textContent=JSON.stringify(refusal);
  return;
}
/*visit{*/function routeState(){
  const old=published?.stack,top=routeTop();
  if(!old||traversing||top[0]===old.at(-1)[0])return;
  /*visit-pop{*/const target=nav.stack.length<old.length&&routeTarget(top);/*}else{*//*}visit-pop*/
  /*private-visit{*/restoreVisit/*}else{*/restore/*}private-visit*/(structuredClone(/*visit-pop{*/routeDrafts.get(top)||target?.[1]||/*}else{*//*}visit-pop*/routeInitial));
  /*visit-pop{*/return [nav,target?.[0]];/*}else{*//*}visit-pop*/
}
/*}else{*//*}visit*/function routeFocus(){document.activeElement?.blur();}
function routePath(node){const path=[];for(;node&&node!==r;node=node.parentElement){if(!node.dataset?.k)return [];path.unshift(node.dataset.k);}return path;}
function routeNode(path,visit,frame/*split-scroll-reader{*/,skipHidden/*}else{*//*}split-scroll-reader*/){let node=r;for(let key of path||[]){/*visit-frame{*/if(frame!==null&&visit!==undefined&&visit!==routeTop()[0]){const match=/^(n\d+)(\[.*\])$/.exec(key);if(match){const pairs=JSON.parse(match[2]),pair=pairs.find(p=>p[0]===frame&&p[1]===visit+':0');if(pair)pair[1]=routeTop()[0]+':0';key=match[1]+JSON.stringify(pairs);}}/*}else{*//*}visit-frame*/node=node&&Array.from(node.children).find(n=>n.dataset.k===key);/*split-scroll-reader{*/if(skipHidden&&node&&(node===skipHidden||routeSplitCovered(node)))return false;/*}else{*//*}split-scroll-reader*/}return path?.length?node:null;}
/*visit-frame{*/function routeOwner(node){for(;node&&node!==r;node=node.parentElement){const frame=node.getAttribute('data-route-frame');if(frame)return JSON.parse(frame).at(-1)?.[0]??null;}return null;}/*}else{*/const routeOwner=()=>null;/*}visit-frame*/
const routeVisible=node=>node&&!node.disabled&&!node.closest('[inert],[hidden],[aria-hidden=true]')&&node.getClientRects().length&&getComputedStyle(node).visibility==='visible';
