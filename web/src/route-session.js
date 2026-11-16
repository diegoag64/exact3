const routeTop=()=>nav.stack.at(-1),routeRoot=routeRows.find(r=>!r.notfound&&r.parent===null);
function routeMove(op,current,raw){const d=routeURL(raw),out={stack:current.stack.slice(),next:current.next},mint=(row,url,params)=>[out.next++,row.name,url,routeRoot.name,paramNames.map(n=>params[n]||''),''];
  if(op==='open'||!out.stack.length){const chain=[];let row=d.row;while(row){chain.unshift(row);row=row.notfound?routeRoot:routeRows[row.parent];}out.stack=chain.map((row,i)=>{const url=i===chain.length-1?d.url:'/'+row.parts.join('/'),old=current.stack[i];return old?.[2]===url?old:mint(row,url,i===chain.length-1?d.params:{});});}
  else if(op==='replace'){if(out.stack.length===1&&out.stack[0][1]!==d.row.name)throw Error('replace cannot change the root route');const old=out.stack.at(-1);out.stack[out.stack.length-1]=[old[0],d.row.name,d.url,old[3],paramNames.map(n=>d.params[n]||''),''];}
  else {const found=op==='go'?out.stack.findLastIndex(e=>e[2]===d.url):-1;if(found>=0)out.stack.length=found+1;else if(out.stack.at(-1)[2]!==d.url)out.stack.push(mint(d.row,d.url,d.params));}
  return out;}
let routeEntry,nav={stack:[],next:0};
try{const d=routeURL(location.pathname+location.search+location.hash,true);routeEntry={status:d.row.notfound?404:200,url:d.url};nav=routeMove('open',nav,d.url);}catch(refusal){routeEntry={status:refusal.reason==='UnknownRoute'?404:400,refusal};r.routeCheck={entry:routeEntry};r.textContent=JSON.stringify(refusal);return;}
let published=null,removed=[],traversing=false,pending;const current=()=>navigation.currentEntry.getState()||{},routeScope=current().scope||crypto.randomUUID(),stamp=()=>navigation.updateCurrentEntry({state:{...current(),scope:routeScope,router:nav}});
function routeFocus(key){for(const n of r.querySelectorAll('[data-k]'))if(n.dataset.k===key)n.focus();}
addEventListener('focusin',()=>navigation.updateCurrentEntry({state:{...current(),focus:document.activeElement?.dataset.k}}));
if(current().router?.stack.at(-1)[2]===routeTop()[2])nav=current().router;
function routeCommit(){const old=published?.stack||[],now=nav.stack,top=routeTop(),same=(a,b)=>a.length===b.length&&a.every((e,i)=>e[0]===b[i][0]),prefix=same(old,now.slice(0,old.length)),entries=navigation.entries(),at=navigation.currentEntry.index;
  removed=old.filter(e=>!now.some(n=>n[0]===e[0])).map(e=>e[0]);const changed=old.at(-1)?.[0]!==top[0]||old.at(-1)?.[2]!==top[2],target=!traversing&&published&&changed&&(entries.findLast(e=>e.index!==at&&e.getState()?.scope===routeScope&&e.getState()?.router?.stack.at(-1)[0]===top[0]&&e.url===location.origin+top[2])||(prefix&&now.length>old.length&&entries[at+1]?.getState()?.scope===routeScope&&entries[at+1]?.url===location.origin+top[2]?entries[at+1]:null));
  if(changed)document.activeElement?.blur();
  if(target){pending=target.key;const focus=target.getState()?.focus;navigation.traverseTo(target.key).finished.then(()=>routeFocus(focus));}
  else {if(changed)history[published&&!traversing&&prefix&&now.length>old.length?'pushState':'replaceState'](null,'',top[2]);stamp();}
  published=nav;
}
function routeGates(){for(const [index,row]of resources.entries()){if(forced.has(index))row.force=true;const enabled=row.gate(),identity=enabled?JSON.stringify(row.request()):null;if(!enabled){row.pending=false;row.failed=false;row.failure=null;row.active=null;}else if(identity!==row.identity||row.force){row.pending=true;row.failed=false;row.failure=null;row.active={resource:index,request:row.request(),forced:!!row.force||row.enabled===false};row.force=false;}row.identity=identity;row.enabled=enabled;}forced.clear();}
navigation.addEventListener('currententrychange',event=>{if(event.navigationType!=='traverse')return;const state=current(),url=location.pathname+location.search;if(pending===navigation.currentEntry.key){pending=null;stamp();}else{traversing=true;turn(()=>{const index=nav.stack.findLastIndex(e=>e[0]===state.router?.stack.at(-1)[0]&&e[2]===url);nav=index>=0?{...nav,stack:nav.stack.slice(0,index+1)}:routeMove('go',nav,url);});traversing=false;}routeFocus(state.focus);});
