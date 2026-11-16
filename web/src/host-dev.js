// The applied projection is also the revision boundary; unchanged turns publish nothing.
let hostApplied=0,hostPresented=0,hostStamp=null,hostRows=[],hostInput={};
for(const kind of ['click','input','popstate'])addEventListener(kind,event=>{hostInput[kind]={trusted:event.isTrusted,serial:(hostInput[kind]?.serial||0)+1};},true);
const hostCommit=commitView;
commitView=()=>{
  const stamp=JSON.stringify(prepared);
  hostCommit();
  if(stamp!==hostStamp){
    hostStamp=stamp;hostRows=prepared;hostApplied++;
    const revision=hostApplied;
    if(typeof requestAnimationFrame==='function')requestAnimationFrame(()=>requestAnimationFrame(()=>{hostPresented=Math.max(hostPresented,revision);}));
  }
};
function hostFind(rows,id){
  for(const row of rows){
    if(row.attrs['data-testid']===id)return row;
    const found=hostFind(row.children||[],id);if(found)return found;
  }
}
function hostTexts(row,out=[]){
  if(!row)return out;
  if(row.text!==undefined)out.push(String(row.text));
  if(row.attrs.value!==undefined)out.push(String(row.attrs.value));
  for(const child of row.children||[])hostTexts(child,out);
  return out;
}
r.sessionHost={
  node:id=>[...r.querySelectorAll('[data-testid]')].find(n=>n.dataset.testid===id),
  texts:id=>hostTexts(hostFind(hostRows,id)),
  inspect(id){
    const node=this.node(id),entry=node&&hostSites[node.dataset.site];
    if(!entry)throw Error('No rendered development site for '+id+'; inspect a mounted test id');
    return {file:entry.file,site:entry.site};
  },
  open(raw){
    let url;try{url=routeURL(raw,true).url;}catch(error){return {Err:error};}
    const result=turn(()=>{nav=routeMove(hostApplied?'go':'open',nav,url);});
    if(result==='CommitRefused')throw turn.error;
    return {Ok:url};
  },
  frame:()=>({at:{applied:hostApplied,presented:hostPresented},url:routeTop()[2],verdict,
    input:hostInput,requests:work.flatMap(w=>{const e=book.get(capabilities.find(c=>c.ticket===w.ticket));return e.status==='Pending'?[{...w,target:e.resource===undefined?hostTargets[1][e.mutation]:hostTargets[0][e.resource]}]:[];}),
    capabilities,cancelled:cancelled.slice()}),
  cancelled:()=>cancelled.splice(0),
  reply:(ticket,reply)=>complete(capabilities.find(c=>c.ticket===ticket),reply)
};
r.routeCheck.open=raw=>{const result=r.sessionHost.open(raw);if(result.Err)throw result.Err;return verdict;};
