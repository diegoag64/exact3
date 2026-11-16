const routeTop=()=>nav.stack.at(-1),routeRoot=routeRows.find(r=>!r.notfound&&r.parent===null);
function routeMove(op,current,raw){const d=routeURL(raw),out={stack:current.stack.slice(),next:current.next},mint=(row,url,params)=>[out.next++,row.name,url,routeRoot.name,paramNames.map(n=>params[n]||''),''];
  if(op==='open'||!out.stack.length){const chain=[];let row=d.row;while(row){chain.unshift(row);row=row.notfound?routeRoot:routeRows[row.parent];}out.stack=chain.map((row,i)=>{const url=i===chain.length-1?d.url:'/'+row.parts.join('/'),old=current.stack[i];return old?.[2]===url?old:mint(row,url,i===chain.length-1?d.params:{});});}
  else if(op==='replace'){if(out.stack.length===1&&out.stack[0][1]!==d.row.name)throw Error('replace cannot change the root route');const old=out.stack.at(-1);out.stack[out.stack.length-1]=[old[0],d.row.name,d.url,old[3],paramNames.map(n=>d.params[n]||''),''];}
  else {const found=op==='go'?out.stack.findLastIndex(e=>e[2]===d.url):-1;if(found>=0)out.stack.length=found+1;else if(out.stack.at(-1)[2]!==d.url)out.stack.push(mint(d.row,d.url,d.params));}
  return out;
}
let routeEntry,nav={stack:[],next:0};
try{const d=routeURL(location.pathname+location.search+location.hash,true);routeEntry={status:d.row.notfound?404:200,url:d.url};nav=routeMove('open',nav,d.url);}catch(refusal){routeEntry={status:refusal.reason==='UnknownRoute'?404:400,refusal};r.routeCheck={entry:routeEntry};r.textContent=JSON.stringify(refusal);return;}
let published=null,removed=[],nativePosition=null,historyPending=null,routePosition=0,ahead=[],forwarding=false;
function routeCommit(){const old=published?.stack||[],now=nav.stack,same=(a,b)=>a.length===b.length&&a.every((e,i)=>e[0]===b[i][0]),stamp=(e,position)=>({exactVisit:e[0],url:e[2],position});removed=old.filter(e=>!now.some(n=>n[0]===e[0])).map(e=>e[0]);
  const consumed=!forwarding&&now.length===old.length+1&&same(old,now.slice(0,-1))&&ahead.at(-1)===now.at(-1)[2];
  if(consumed||forwarding&&ahead.at(-1)===now.at(-1)[2])ahead.pop();else if(now.length<old.length&&same(now,old.slice(0,now.length)))ahead.push(...old.slice(now.length).reverse().map(e=>e[2]));else if(!same(old,now))ahead=[];
  const prefix=now.length<old.length?same(now,old.slice(0,now.length)):same(old,now.slice(0,old.length)),position=published?routePosition+(prefix?now.length-old.length:0):now.length-1;
  if(!published)now.forEach((e,i)=>history[i?'pushState':'replaceState'](stamp(e,i),'',e[2]));
  else if(consumed){historyPending=position;history.go(1);}
  else if(nativePosition===null&&position>routePosition){for(let i=old.length;i<now.length;i++)history.pushState(stamp(now[i],routePosition+i-old.length+1),'',now[i][2]);}
  else if(position!==(nativePosition??routePosition)){historyPending=position;history.go(position-(nativePosition??routePosition));}
  else history.replaceState(stamp(now.at(-1),position),'',now.at(-1)[2]);
  routePosition=position;published=nav;
}
function routeGates(){for(const [index,row]of resources.entries()){if(forced.has(index))row.force=true;const enabled=row.gate(),identity=enabled?JSON.stringify(row.request()):null;if(!enabled){row.pending=false;row.failed=false;row.failure=null;row.active=null;}else if(identity!==row.identity||row.force){row.pending=true;row.failed=false;row.failure=null;row.active={resource:index,request:row.request(),forced:!!row.force||row.enabled===false};row.force=false;}row.identity=identity;row.enabled=enabled;}forced.clear();}
addEventListener('popstate',event=>{if(historyPending===event.state?.position){historyPending=null;history.replaceState({exactVisit:routeTop()[0],url:routeTop()[2],position:routePosition},'',routeTop()[2]);return;}const source=routeTop()[0],back=event.state?.position<routePosition;if(!back&&!ahead.length){historyPending=routePosition;history.go(routePosition-(event.state?.position??routePosition));return;}nativePosition=event.state?.position??routePosition;forwarding=!back;turn(()=>{if(source!==routeTop()[0])return;const index=Math.max(0,nav.stack.length-1-(routePosition-nativePosition));nav=back?{...nav,stack:nav.stack.slice(0,index+1)}:routeMove('go',nav,ahead.at(-1));});nativePosition=null;forwarding=false;if(historyPending===null&&location.pathname+location.search!==routeTop()[2])history.replaceState({exactVisit:routeTop()[0],url:routeTop()[2],position:routePosition},'',routeTop()[2]);});
