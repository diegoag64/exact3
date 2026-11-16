// The applied projection is also the revision boundary; unchanged turns publish nothing.
// A held page (the helper's EXACT_SESSION_HOLD_PRESENTATION) applies and never presents.
let hostApplied=0,hostPresented=0,hostStamp=null,hostRows=[],hostInput={};
for(const kind of ['click','input','popstate'])addEventListener(kind,event=>{hostInput[kind]={trusted:event.isTrusted,serial:(hostInput[kind]?.serial||0)+1};},true);
const hostCommit=commitView;
commitView=()=>{
  const stamp=JSON.stringify(prepared);
  hostCommit();
  if(stamp!==hostStamp){
    hostStamp=stamp;hostRows=prepared;hostApplied++;
    const revision=hostApplied;
    if(typeof requestAnimationFrame==='function'&&!self.exactSessionHeld)requestAnimationFrame(()=>requestAnimationFrame(()=>{hostPresented=Math.max(hostPresented,revision);}));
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
  setTokens(styles,sites){hostStyles=styles;hostSites.splice(0,hostSites.length,...sites);prepared=view();commitView();},
  style(id,property){
    const css=hostProperties[property];if(!css)throw Error('No development property '+property+'; use a published style property');
    const node=this.node(id);if(!node)return null;
    const value=getComputedStyle(node).getPropertyValue(css);
    if(css!=='color')return value;
    if(!/^rgba?\(/.test(value))throw Error('Cannot normalise '+value+'; use an sRGB colour');
    const [red,green,blue,alpha=1]=value.match(/[\d.]+/g).map(Number);
    return '#'+[red,green,blue,Math.round(alpha*255)].map(v=>Math.round(v).toString(16).padStart(2,'0')).join('');
  },
  inspect(id){
    const node=this.node(id),entry=node&&hostSites[node.dataset.site];
    if(!entry)throw Error('No rendered development site for '+id+'; inspect a mounted test id');
    return {file:entry.file,site:entry.site};
  },
  // `lookup`: each element a plan site in `sites` made, in tree order, with the keys of the rows
  // it is in, outermost first. A row's elements share `data-k` `n<node>r<region>:<key JSON>:<ordinal>`.
  mounted:sites=>[...r.querySelectorAll('[data-site]')].filter(n=>sites.includes(+n.dataset.site)).map(n=>{
    const keys=[];let row;
    for(let e=n;e&&e!==r;e=e.parentElement){const m=/^n\d+(r\d+:.*):\d+$/.exec(e.dataset.k||'');if(m&&m[1]!==row){row=m[1];keys.unshift(row.slice(row.indexOf(':')+1));}}
    return {site:+n.dataset.site,keys,node:null,test_id:n.dataset.testid??null};
  }),
  // `wait web --state`: each root state path's committed value in the persisted text form
  // (records positional, `none` as null); the session evaluates the expression.
  state:paths=>{
    const held=read(),out=[];
    for(const path of paths){
      const i=hostSlots.indexOf(path);
      if(i<0)return {Err:'state `'+path+'` is not held by this page; wait on the text it shows'};
      out.push(JSON.stringify(held[i],(k,v)=>v===undefined?null:typeof v==='number'&&!Number.isFinite(v)?String(v):v)??'null');
    }
    return {Ok:out};
  },
  open:hostOpen,
  frame:()=>({at:{applied:hostApplied,presented:hostPresented},url:hostURL(),verdict,
    input:hostInput,requests:work.flatMap(w=>{const e=book.get(capabilities.find(c=>c.ticket===w.ticket));return e.status==='Pending'?[{...w,target:e.resource===undefined?hostTargets[1][e.mutation]:hostTargets[0][e.resource]}]:[];}),
    capabilities,cancelled:cancelled.slice()}),
  cancelled:()=>cancelled.splice(0),
  reply:(ticket,reply)=>complete(capabilities.find(c=>c.ticket===ticket),reply)
};
