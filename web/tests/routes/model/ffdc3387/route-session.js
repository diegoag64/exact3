/*tabs{*/function routeShape(value){return Object.defineProperties(value,{stack:{get(){return this.tabs.find(t=>t[0]===this.tab)?.[1]||[];},set(v){this.tabs.find(t=>t[0]===this.tab)[1]=v;},enumerable:true},0:{get(){return this.tab;}},1:{get(){return this.tabs;}},2:{get(){return this.next;}}});}
const routeTop=()=>nav.stack.at(-1);
/*}else{*/const routeTop=()=>nav.stack.at(-1),routeRoot=routeRows.find(r=>!r.notfound&&r.parent===null);/*}tabs*/
/*tabs{*/function routeMove(op,current,raw,d){routeCapture();const out=routeShape({tabs:current.tabs.map(t=>[t[0],t[1].slice()]),tab:current.tab,next:current.next}),mint=(row,url,params,tab=out.tab)=>[out.next++,row.name,url,tab,/*path-params{*/paramNames.map(n=>params?.[n]||'')/*}else{*/[]/*}path-params*/,''];
  if(op==='select'){const tab=out.tabs.find(t=>t[0]===raw);if(!tab)throw Error('select needs a declared tab');if(out.tab===raw)tab[1]=tab[1].slice(0,1);out.tab=raw;return out;}
  /*back{*/if(op==='back'){out.stack=out.stack.slice(0,Math.max(1,out.stack.length-1));return out;}/*}else{*//*}back*/
  d??=routeURL(raw);let root=/*fallback{*/d.row.notfound?routeRows.find(r=>!r.notfound&&r.parent===null):/*}else{*//*}fallback*/d.row;while(root.parent!==null)root=routeRows[root.parent];
  if(!out.tabs.length)for(const row of routeRows.filter(r=>!r.notfound&&r.parent===null)){const selected=d.row===row;out.tabs.push([row.name,[mint(row,selected?d.url:routePathname(row),selected?d.params:null,row.name)]]);}
  if(op==='open'){out.tab=root.name;}
  if(op==='go'&&!out.stack.some(e=>e[2]===d.url)){const tab=out.tabs.find(t=>t[0]!==out.tab&&t[1].at(-1)?.[2]===d.url);if(tab){out.tab=tab[0];return out;}}
  const routeRoot=root;/*}else{*/function routeMove(op,current,raw,d){routeCapture();d??=routeURL(raw);const out={stack:current.stack.slice(),next:current.next},mint=(row,url,params)=>[out.next++,row.name,url,routeRoot.name,/*path-params{*/paramNames.map(n=>params[n]||'')/*}else{*/[]/*}path-params*/,''];/*}tabs*/
  if(op==='open'||!out.stack.length){
    const chain=[d];
    for(let row=/*fallback{*/d.row.notfound?routeRoot:/*}else{*//*}fallback*/routeRows[d.row.parent];row;row=routeRows[row.parent])
      chain.push(/*ancestor{*/routeAncestor(row,d.params)/*}else{*/{row,params:Object.create(null),url:routePathname(row)}/*}ancestor*/);
    out.stack=chain.reverse().map(({row,params,url},i)=>{const /*tabs{*/old=out.stack[i];/*}else{*/old=current.stack[i];/*}tabs*/return old?.[2]===url?old:mint(row,url,params);});
  }
  /*replace{*/else if(op==='replace'){if(out.stack.length===1&&out.stack[0][1]!==d.row.name)throw Error('replace cannot change the root route');const old=out.stack.at(-1);out.stack[out.stack.length-1]=[old[0],d.row.name,d.url,old[3],/*path-params{*/paramNames.map(n=>d.params[n]||'')/*}else{*/[]/*}path-params*/,''];}/*}else{*//*}replace*/
  else {const found=op==='go'?out.stack.findLastIndex(e=>e[2]===d.url):-1;if(found>=0)out.stack.length=found+1;else if(out.stack.at(-1)[2]!==d.url)out.stack.push(mint(d.row,d.url,d.params));}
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
/*tabs{*/let routeEntry,nav=routeShape({tabs:[],tab:'',next:0});/*}else{*/let routeEntry,nav={stack:[],next:0};/*}tabs*/
let published=null,traversing=false,publishing=0,pending;const current=()=>navigation.currentEntry.getState()||{},routeScope=current().scope||crypto.randomUUID();
function stamp(){navigation.updateCurrentEntry({state:{...current(),scope:routeScope,router:nav/*visit{*/,visitState:/*private-visit{*/visitRecord()/*}else{*/read()/*}private-visit*//*}else{*//*}visit*/}});/*route.retire*/}
try{const d=routeURL(location.pathname+location.search+location.hash,true);routeEntry={status:d.row.notfound?404:200,url:d.url};nav=routeMove('open',nav,d.url,d);}catch(refusal){routeEntry={status:refusal.reason==='UnknownRoute'?404:400,refusal};r.routeCheck={entry:routeEntry};r.textContent=JSON.stringify(refusal);return;}
function routeFocus(){document.activeElement?.blur();}
function routePath(node){const path=[];for(;node&&node!==r;node=node.parentElement){if(!node.dataset?.k)return [];path.unshift(node.dataset.k);}return path;}
function routeNode(path,visit,frame){let node=r;for(let key of path||[]){if(frame!==null&&visit!==undefined&&visit!==routeTop()[0]){const match=/^(n\d+)(\[.*\])$/.exec(key);if(match){const pairs=JSON.parse(match[2]),pair=pairs.find(p=>p[0]===frame&&p[1]===visit+':0');if(pair)pair[1]=routeTop()[0]+':0';key=match[1]+JSON.stringify(pairs);}}node=node&&Array.from(node.children).find(n=>n.dataset.k===key);}return path?.length?node:null;}
function routeOwner(node){for(;node&&node!==r;node=node.parentElement){const frame=node.getAttribute('data-route-frame');if(frame)return JSON.parse(frame).at(-1)?.[0]??null;}return null;}
const routeVisible=node=>node&&!node.disabled&&!node.closest('[inert],[hidden],[aria-hidden=true]')&&node.getClientRects().length&&getComputedStyle(node).visibility==='visible';
