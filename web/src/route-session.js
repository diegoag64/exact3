/*tabs{*/function routeShape(value){return Object.defineProperties(value,{stack:{get(){return this.tabs.find(t=>t[0]===this.tab)?.[1]||[];},set(v){this.tabs.find(t=>t[0]===this.tab)[1]=v;},enumerable:true},0:{get(){return this.tab;}},1:{get(){return this.tabs;}},2:{get(){return this.next;}}});}
const routeTop=()=>nav.stack.at(-1);
/*}else{*/const routeTop=()=>nav.stack.at(-1),routeRoot=routeRows.find(r=>!r.notfound&&r.parent===null);/*}tabs*/
/*tabs{*/function routeMove(op,current,raw){routeCapture();const out=routeShape({tabs:current.tabs.map(t=>[t[0],t[1].slice()]),tab:current.tab,next:current.next}),mint=(row,url,params,tab=out.tab)=>[out.next++,row.name,url,tab,paramNames.map(n=>params[n]||''),''];
  if(op==='select'){const tab=out.tabs.find(t=>t[0]===raw);if(!tab)throw Error('select needs a declared tab');if(out.tab===raw)tab[1]=tab[1].slice(0,1);out.tab=raw;return out;}
  if(op==='back'){out.stack=out.stack.slice(0,Math.max(1,out.stack.length-1));return out;}
  const d=routeURL(raw);let root=d.row.notfound?routeRows.find(r=>!r.notfound&&r.parent===null):d.row;while(root.parent!==null)root=routeRows[root.parent];
  if(!out.tabs.length)for(const row of routeRows.filter(r=>!r.notfound&&r.parent===null)){const own=row.name===root.name;out.tabs.push([row.name,[mint(row,own&&d.row===row?d.url:'/'+row.parts.join('/'),own?d.params:{},row.name)]]);}
  if(op==='open'){out.tab=root.name;}
  if(op==='go'&&!out.stack.some(e=>e[2]===d.url)){const tab=out.tabs.find(t=>t[0]!==out.tab&&t[1].at(-1)?.[2]===d.url);if(tab){out.tab=tab[0];return out;}}
  const routeRoot=root;/*}else{*/function routeMove(op,current,raw){routeCapture();const d=routeURL(raw),out={stack:current.stack.slice(),next:current.next},mint=(row,url,params)=>[out.next++,row.name,url,routeRoot.name,paramNames.map(n=>params[n]||''),''];/*}tabs*/
  if(op==='open'||!out.stack.length){const chain=[];let row=d.row;while(row){chain.unshift(row);row=row.notfound?routeRoot:routeRows[row.parent];}out.stack=chain.map((row,i)=>{const url=i===chain.length-1?d.url:'/'+row.parts.join('/'),/*tabs{*/old=out.stack[i];/*}else{*/old=current.stack[i];/*}tabs*/return old?.[2]===url?old:mint(row,url,i===chain.length-1?d.params:{});});}
  else if(op==='replace'){if(out.stack.length===1&&out.stack[0][1]!==d.row.name)throw Error('replace cannot change the root route');const old=out.stack.at(-1);out.stack[out.stack.length-1]=[old[0],d.row.name,d.url,old[3],paramNames.map(n=>d.params[n]||''),''];}
  else {const found=op==='go'?out.stack.findLastIndex(e=>e[2]===d.url):-1;if(found>=0)out.stack.length=found+1;else if(out.stack.at(-1)[2]!==d.url)out.stack.push(mint(d.row,d.url,d.params));}
  return out;}
/*tabs{*/let routeEntry,nav=routeShape({tabs:[],tab:'',next:0});/*}else{*/let routeEntry,nav={stack:[],next:0};/*}tabs*/
let published=null,traversing=false,publishing=0,pending;const current=()=>navigation.currentEntry.getState()||{},routeScope=current().scope||crypto.randomUUID();
function stamp(){navigation.updateCurrentEntry({state:{...current(),scope:routeScope,router:nav}});/*route.retire*/}
try{const d=routeURL(location.pathname+location.search+location.hash,true);routeEntry={status:d.row.notfound?404:200,url:d.url};nav=routeMove('open',nav,d.url);}catch(refusal){routeEntry={status:refusal.reason==='UnknownRoute'?404:400,refusal};r.routeCheck={entry:routeEntry};r.textContent=JSON.stringify(refusal);return;}
function routeFocus(){document.activeElement?.blur();}
function routePath(node){const path=[];for(;node&&node!==r;node=node.parentElement){if(!node.dataset?.k)return [];path.unshift(node.dataset.k);}return path;}
function routeNode(path,visit,frame){let node=r;for(let key of path||[]){if(frame!==null&&visit!==undefined&&visit!==routeTop()[0]){const match=/^(n\d+)(\[.*\])$/.exec(key);if(match){const pairs=JSON.parse(match[2]),pair=pairs.find(p=>p[0]===frame&&p[1]===visit+':0');if(pair)pair[1]=routeTop()[0]+':0';key=match[1]+JSON.stringify(pairs);}}node=node&&Array.from(node.children).find(n=>n.dataset.k===key);}return path?.length?node:null;}
function routeOwner(node){for(;node&&node!==r;node=node.parentElement){const frame=node.getAttribute('data-route-frame');if(frame)return JSON.parse(frame).at(-1)?.[0]??null;}return null;}
const routeVisible=node=>node&&!node.disabled&&!node.closest('[inert],[hidden],[aria-hidden=true]')&&node.getClientRects().length&&getComputedStyle(node).visibility==='visible';
function routeCapture(){if(!published||traversing||publishing)return;const focus=routePath(document.activeElement);if(focus.length)navigation.updateCurrentEntry({state:{...current(),focus,focusVisit:routeTop()[0],focusFrame:routeOwner(document.activeElement)}});}
function routeHeading(node=r,within=false){if(node.inert||node.hidden)return;within||=!!node.getAttribute('data-route-frame');if(within&&(/^h[1-6]$/i.test(node.tagName)||node.getAttribute('role')==='heading'))return routeVisible(node)?node:null;for(const child of node.children){const heading=routeHeading(child,within);if(heading)return heading;}}
function routeRestore(){let node=routeNode(current().focus,current().focusVisit,current().focusFrame);if(!routeVisible(node)){node=routeHeading()||routeHeading(r,true);if(node)node.setAttribute('tabindex','-1');}node?.focus({preventScroll:true});}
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
/*}visit*/function routeCommit(){publishing++;try{if(publishing>1)return;const before=published?.stack.at(-1),focused=routeTop();if(before?.[0]!==focused[0]||before?.[2]!==focused[2])routeFocus();const old=published?.stack||[],now=nav.stack,top=now.at(-1),prev=old.at(-1),url=top[2];
  const tabChanged=published?.tab!==nav.tab,changed=tabChanged||prev?.[0]!==top[0]||prev?.[2]!==url,target=!traversing&&!tabChanged&&changed&&now.length<old.length&&routeTarget(top);
  if(target){pending=target.key;navigation.traverseTo(target.key);}
  else {if(changed&&(published&&!traversing||location.pathname+location.search!==url))history[published&&!traversing&&(tabChanged||now.length>old.length&&old.every((e,i)=>e[0]===now[i][0]))?'pushState':'replaceState'](null,'',url);stamp();}
  if(published&&changed&&!traversing&&!target)scrollTo({left:0,top:0,behavior:'instant'});published=nav;}finally{publishing--;}
}
function routeGates(){for(const [index,row]of resources.entries()){if(forced.has(index))row.force=true;const enabled=row.gate(),identity=enabled?JSON.stringify(row.request()):null;if(!enabled){row.pending=false;row.failed=false;row.failure=null;row.active=null;}else if(identity!==row.identity||row.force){row.pending=true;row.failed=false;row.failure=null;row.active={resource:index,request:row.request(),forced:!!row.force||row.enabled===false};row.force=false;}row.identity=identity;row.enabled=enabled;}forced.clear();}
navigation.addEventListener('currententrychange',event=>{if(event.navigationType!=='traverse')return;const state=current(),url=location.pathname+location.search;if(pending===navigation.currentEntry.key){pending=null;stamp();}else{traversing=true;turn(()=>{/*tabs{*/if(state.router?.tab&&nav.tabs.some(t=>t[0]===state.router.tab))nav=routeShape({...nav,tab:state.router.tab});const id=state.router?.stack.at(-1)[0],index=nav.stack.findLastIndex(e=>e[0]===id&&e[2]===url);if(index>=0){nav=routeShape({tabs:nav.tabs.map(t=>t[0]===nav.tab?[t[0],t[1].slice(0,index+1)]:t),tab:nav.tab,next:nav.next});}else nav=routeMove('go',nav,url);/*}else{*/const index=nav.stack.findLastIndex(e=>e[0]===state.router?.stack.at(-1)[0]&&e[2]===url);nav=index>=0?{...nav,stack:nav.stack.slice(0,index+1)}:routeMove('go',nav,url);/*}tabs*/});traversing=false;}routeRestore();});
