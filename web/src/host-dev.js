// The applied projection is also the revision boundary; unchanged turns publish nothing.
// A held page (the helper's EXACT_SESSION_HOLD_PRESENTATION) applies and never presents.
let hostApplied=0,hostPresented=0,hostStamp=null,hostRows=[],hostInput={},hostReading=false;
for(const kind of ['click','input','popstate'])addEventListener(kind,event=>{hostInput[kind]={trusted:event.isTrusted,serial:(hostInput[kind]?.serial||0)+1};},true);
let hostNodes=[],hostNamed=new Map(),hostNumbers=new WeakMap(),hostStyleVisits=0,hostIndexVisits=0,hostMutationVisits=0;
function hostIndex(){
  hostNodes=[...r.querySelectorAll('[data-site]')];hostIndexVisits+=hostNodes.length;hostNamed=new Map();hostNumbers=new WeakMap();
  hostNodes.forEach((node,index)=>{hostIndexVisits++;hostNumbers.set(node,index);if(!hostNamed.has(node.dataset.testid))hostNamed.set(node.dataset.testid,node);});
}
function hostChanged(records){
  let changed=false;
  for(const record of records){
    hostMutationVisits++;
    if(record.type==='attributes')changed||=record.oldValue!==record.target.getAttribute(record.attributeName);
    else for(const node of [...record.addedNodes,...record.removedNodes]){hostMutationVisits++;changed||=node.nodeType===1;}
  }
  if(changed)hostIndex();
}
const hostMutations=typeof MutationObserver==='function'?new MutationObserver(hostChanged):null;
if(hostMutations){
  hostMutations.observe(r,{subtree:true,childList:true,attributes:true,attributeOldValue:true,attributeFilter:['data-site','data-testid']});
  hostIndex();
}
const hostCommit=commitView;
commitView=()=>{
  const stamp=JSON.stringify(prepared);
  hostCommit();if(hostMutations)hostChanged(hostMutations.takeRecords());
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
// A named text read uses current page inputs, including deferred covered bindings.
// Reading prepares no DOM and advances no revision; normal turns keep covered rows.
if(typeof kept==='function'){const hostKept=kept;kept=(id,key,inputs,compute)=>hostReading?compute():hostKept(id,key,inputs,compute);}
function hostReadRows(){hostReading=true;try{return view();}finally{hostReading=false;}}
r.sessionHost={
  node:id=>[...r.querySelectorAll('[data-testid]')].find(n=>n.dataset.testid===id),
  texts:id=>hostTexts(hostFind(hostReadRows(),id)),
  setTokens(styles,sites){hostStyles=styles;hostSites.splice(0,hostSites.length,...sites);prepared=view();commitView();},
  style(id,property){
    const schema=hostStyleSchema[property];if(!schema)throw Error('No schema style property '+property+'; use a schema style property');
    const css=hostProperties[property];
    const node=this.node(id);if(!node)return null;
    if(!css)return String(schema.value);
    const value=getComputedStyle(node).getPropertyValue(css);
    if(css!=='color')return value;
    if(!/^rgba?\(/.test(value))throw Error('Cannot normalise '+value+'; use an sRGB colour');
    const [red,green,blue,alpha=1]=value.match(/[\d.]+/g).map(Number);
    return '#'+[red,green,blue,Math.round(alpha*255)].map(v=>Math.round(v).toString(16).padStart(2,'0')).join('');
  },
  styleVisits:()=>hostStyleVisits,
  styleIndexVisits:()=>hostIndexVisits,
  styleMutationVisits:()=>hostMutationVisits,
  styleTrace(id,property){
    if(!hostMutations)throw Error('Style provenance requires MutationObserver; use a browser session');
    hostStyleVisits=0;
    const schema=hostStyleSchema[property];if(!schema)throw Error('No schema style property '+property+'; use a schema style property');
    const number=n=>hostNumbers.get(n),numeric=/^(?:node )?([0-9]+)$/.exec(id);
    hostStyleVisits++;
    const first=numeric&&Number(numeric[1])<=0xffffffff?hostNodes[Number(numeric[1])]:hostNamed.get(id);if(!first)throw Error('No mounted node '+id+'; use a mounted test id or node number');
    const read=n=>{
      let binding=hostSites[n.dataset.site]?.origins.bindings[property];
      const entry=hostSites[n.dataset.site],css=hostProperties[property],selection=n.dataset.selection?JSON.parse(n.dataset.selection)[property]:undefined;
      if(selection){
        const winner=selection.winner;
        if(winner!==null&&(!Number.isInteger(winner)||winner<0||winner>=selection.candidates.length))throw Error('Invalid winning declaration; rebuild development sites');
        if(!Array.isArray(selection.guards)||selection.guards.length!==selection.candidates.length||(winner===null?selection.guards.some(Boolean):selection.guards[winner]!==true))throw Error('Losing declaration claimed as winner; rebuild development sites');
        delete selection.guards;
        if(winner!==null)binding=selection.inputs[0]?.kind==='condition'?{kind:'shared',declaration:selection.candidates[winner],applying:{...entry.site.source,file:entry.file,line:entry.position[0],col:entry.position[1],end_line:entry.position[2],end_col:entry.position[3]}}:{kind:'authored',range:selection.candidates[winner]};
      }
      let value=css?getComputedStyle(n).getPropertyValue(css):String(schema.value);
      if(property==='text_color'&&/^rgba?\(/.test(value)){
        const [red,green,blue,alpha=1]=value.match(/[\d.]+/g).map(Number);
        value='#'+[red,green,blue,Math.round(alpha*255)].map(v=>Math.round(v).toString(16).padStart(2,'0')).join('');
      }
      let own=binding&&n.style.getPropertyValue(css)!=='inherit',origin=own?binding:{kind:'default',owner:'css'};
      const omitted=entry?.origins.omitted?.[property];
      if(!own&&omitted){
        if(omitted.refused)throw Error(omitted.refused);
        for(const key of ['applying','alias','declaration']){hostStyleVisits++;const range=omitted.record?.[key];if(!range?.file||!(range.start<range.end))throw Error('Invalid omitted chain; rebuild development sites');}
        origin={kind:'omitted',record:omitted.record,default:origin};
        return [{node:number(n),property,value,origin}];
      }
      if(!own&&schema.inherited){
        for(let parent=n.parentElement;parent&&parent!==r;parent=parent.parentElement){
          if(hostSites[parent.dataset.site]?.origins.bindings[property]){
            origin={kind:'inherited',node:number(parent),property};
            return [{node:number(n),property,value,origin},...read(parent)];
          }
        }
      }
      if(own){
        const token=entry.site.tokens.find(([p])=>p===property)?.[1],links=entry.origins.tokens[token];
        if(token&&links?.length)origin={kind:'token',name:token,binding,links};
      }
      return [{node:number(n),property,value,origin,...(selection?{selection}:{})}];
    };
    return read(first);
  },
  inspect(id){
    const node=this.node(id),entry=node&&hostSites[node.dataset.site];
    if(!entry)throw Error('No rendered development site for '+id+'; inspect a mounted test id');
    return {file:entry.file,site:entry.site};
  },
  // Lookup returns emitter row keys in lexical order, without duplicate-key ordinals.
  // Scoped identities carry all enclosing [region, key] frames; legacy rows carry one.
  mounted:sites=>[...r.querySelectorAll('[data-site]')].filter(n=>sites.includes(+n.dataset.site)).map(n=>{
    const keys=[];let row;
    for(let e=n;e&&e!==r;e=e.parentElement){
      const identity=e.dataset.k||'',scoped=/^(?:n\d+|m\d+-\d+)(\[.*)$/s.exec(identity);
      if(scoped){
        let frames;try{frames=JSON.parse(scoped[1]);}catch{throw Error('Invalid emitted row frames; rebuild the development publication');}
        if(!Array.isArray(frames)||frames.some(f=>!Array.isArray(f)||f.length!==2||!Number.isInteger(f[0])||typeof f[1]!=='string'||!/:\d+$/.test(f[1])))throw Error('Invalid emitted row frame; rebuild the development publication');
        keys.push(...frames.map(([,key])=>key.slice(0,key.lastIndexOf(':'))));break;
      }
      const m=/^n\d+(r\d+:.*):\d+$/.exec(identity);if(m&&m[1]!==row){row=m[1];keys.unshift(row.slice(row.indexOf(':')+1));}
    }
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
