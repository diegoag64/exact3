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
  stateSchema:hostStateSchema,
  state:({paths,schema})=>{
    if(schema!==hostStateSchema)return {Err:'state schema mismatch. Close and open the app on the current source.'};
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
