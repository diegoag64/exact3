// The suppression precedes both the parser's recorder and the activation script.
export function beforeRecorder(){
  if(window.nativeControlValue)return;
  window.parserWrites=[];
  window.propertyReads={};
  window.quietReads=[];
  window.nativeControlValue=new Map();
  for(const [proto,key] of [[HTMLInputElement.prototype,'value'],[HTMLInputElement.prototype,'checked'],
    [HTMLSelectElement.prototype,'value'],[HTMLSelectElement.prototype,'selectedIndex']]){
    const prop=Object.getOwnPropertyDescriptor(proto,key);
    window.nativeControlValue.set((proto===HTMLInputElement.prototype?'input':'select')+'/'+key,prop.get);
    Object.defineProperty(proto,key,{...prop,get(){
      const field=this.dataset.testid;
      if(this.isConnected&&field?.match(/^f\d+$/)){
        const phase=window.event?.type??(document.currentScript?'publication':'task');
        const id=[phase,field,key].join('/');
        window.propertyReads[id]=(window.propertyReads[id]??0)+1;
        if(window.measureQuiet){
          const trace=new Error().stack.split('\n').map(line=>line.trim().replace(/^at /,'').split(/[@ (]/)[0]);
          const has=name=>trace.some(frame=>frame===name||frame.endsWith('.'+name));
          const sample=has('_sample')||has('sampleChoices')||has('sample');
          const cause=has('observeDocument')?phase:
            sample&&has('captureControls')?'restoration sample':
            sample?'recorder handoff':has('captureControls')?'capture before adoption':
            has('publishRestoredChoices')?'pageshow write guard':has('controlPublish')?'publish':has('controlActivate')||has('controlAdopt')||has('adopt')?'adopt':
            has('controlRepair')&&has('controlSnapshot')?'history repair':
            has('controlSnapshot')||phase==='pageshow'&&has('controlRead')?'history wake':
            has('controlRepair')?'repair':'other';
          window.quietReads.push([phase,field,key,cause]);
        }
      }
      return prop.get.call(this);
    },set(value){
      if(!window.observation&&this.isConnected&&this.dataset.testid?.match(/^f\d+$/))
        window.parserWrites.push([this.dataset.testid,key,String(value),String(prop.get.call(this))]);
      prop.set.call(this,value);
    }});
  }
  window.originalHelper=window.mark=window.choiceInput=()=>{};
  for(const type of ['beforeinput','input','change'])addEventListener(type,e=>{
    if(!window.observation?.suppress){if(e.type==='input')window.recordInput?.(e);return;}
    window.silentEvent(e);
    e.stopImmediatePropagation();
  },true);
}

// Installed after the fields exist and before the activation script. The page's
// application traces are plain rendered text. The observer never calls a handler.
export function observe({paced,controls,reads,press,normalizes,restore,prior,back,clear,submit,resume}) {
  const by=id=>document.querySelector('[data-testid="'+id+'"]');
  const nodes=controls.map((_,i)=>by('f'+i));
  const read=n=>n?String(window.nativeControlValue.get(n.localName+'/'+(n.type==='checkbox'?'checked':'value')).call(n)):'absent';
  const shown=()=>controls.map((_,i)=>read(by('f'+i)));
  const state=window.observation={edits:[],gestures:[],steps:[],simultaneous:[],phases:{},left:shown()};
  // A plain reader only stores its argument, so each delivery is a change of its slot's
  // rendered text. The mutation records keep every value in order, also within one task.
  const models=controls.map((_,i)=>by('m'+i)),texts=models.map(n=>[...n.childNodes]),values=new Map();
  const rendered=models.map(n=>n.textContent),delivered=[];
  for(const nodes of texts)for(const n of nodes)values.set(n,n.textContent);
  function deliver(records){
    // A text node held this value until its next recorded change.
    const after=(node,k)=>{
      for(let j=k+1;j<records.length;j++)if(records[j].type==='characterData'&&records[j].target===node)return records[j].oldValue;
      return node.textContent;
    };
    records.forEach((record,k)=>{
      if(record.type==='characterData'){
        if(values.has(record.target))values.set(record.target,after(record.target,k));
      }else{
        let i=models.indexOf(record.target);
        if(i<0){
          // The element itself was replaced: follow the new one.
          for(const node of record.addedNodes){
            const found=node.nodeType===1&&(node.dataset.testid?.match(/^m\d+$/)?node:node.querySelector('[data-testid^=m]'));
            const index=found?Number(found.dataset.testid.slice(1)):-1;
            if(index>=0&&found.dataset.testid==='m'+index&&models[index]!==found){
              models[index]=found;texts[index]=[...found.childNodes];
              for(const n of texts[index])values.set(n,after(n,k));
              i=index;
            }
          }
          if(i<0)return;
        }else{
          texts[i]=texts[i].filter(n=>![...record.removedNodes].includes(n));
          for(const n of record.addedNodes){texts[i].push(n);values.set(n,after(n,k));}
        }
      }
      texts.forEach((nodes,i)=>{
        const text=nodes.map(n=>values.get(n)).join('');
        if(text!==rendered[i]){rendered[i]=text;delivered.push(i+'='+text);}
      });
    });
  }
  const renders=new MutationObserver(deliver);
  renders.observe(document.documentElement,{subtree:true,childList:true,characterData:true,characterDataOldValue:true});
  const deliveries=()=>{deliver(renders.takeRecords());return delivered;};
  state.recorder=[...document.querySelectorAll('*')].some(n=>Array.isArray(n._log));
  state.tasks=[];state.boundaries=[];state.restorations=[];
  let serial=0,task='0/initial',events=[],enter=false;
  const beginTask=label=>{task=++serial+'/'+label;};
  const normalized=(i,v)=>normalizes?.[i]==='v.trim()'?v.trim():normalizes?.[i]==='v.toUpperCase()'?v.toUpperCase():v;
  let seen=shown(), applying=false, nativeAct=false;
  const writes=controls.map(()=>[]),writePhases=controls.map(()=>[]);
  for(const [field,key,value,before] of window.parserWrites){
    const i=Number(field.slice(1));writes[i].push([key,value]);writePhases[i].push(['publication',key,value,before]);
  }
  // A property assignment alone sends no notification. Track which changed
  // values survived to an independent native event or adoption observation.
  const pending=controls.map(()=>null), anchors=shown();
  state.required=[];
  const cohorts=[];let first=0;
  function notice(i){
    const row=pending[i];
    if(!row||read(nodes[i])!==row.value)return;
    state.required[row.at]=anchors[i]!==row.value;
    anchors[i]=row.value;
    pending[i]=null;
  }
  function boundary(event){
    state.boundaries.push([state.edits.length,task,event?.type??event??'adoption']);
    sample();
    nodes.forEach((_,i)=>notice(i));
    if(state.edits.length>first){
      cohorts.push([first,state.edits.length-first]);
      first=state.edits.length;
    }
  }
  window.observeBoundary=boundary;
  const changed=(i,v)=>{
    if(seen[i]===v)return;
    seen[i]=v;
    state.left[i]=v;
    if(controls[i][1]){
      const at=state.edits.push(i+'='+v)-1;
      state.required[at]=false;state.tasks.push(task);
      pending[i]={at,value:v,delivered:deliveries().length};
    }
  };
  function sample() {
    if(back && !nativeAct) nodes.forEach((n,i)=>{
      const value=read(n);
      if(seen[i]!==value&&prior?.[i]===value)state.restorations.push([task,i,value]);
      changed(i,value);
    });
  }
  // An application write must never become an expected edit. Observe a native
  // restoration just before a writer could erase it, even between two tasks.
  for(const [proto,key] of [[HTMLInputElement.prototype,'value'],[HTMLInputElement.prototype,'checked'],
    [HTMLSelectElement.prototype,'value'],[HTMLSelectElement.prototype,'selectedIndex']]) {
    const prop=Object.getOwnPropertyDescriptor(proto,key);
    Object.defineProperty(proto,key,{...prop,set(v) {
      const i=nodes.indexOf(this);
      if(i>=0 && back && !nativeAct && seen[i]!==read(this)){
        if(prior?.[i]===read(this))state.restorations.push([task,i,read(this)]);
        changed(i,read(this));
      }
      if(i>=0&&!applying){
        if(pending[i])boundary();
        writes[i].push([key,String(v)]);
        writePhases[i].push([window.event?.type??(document.currentScript?'publication':'task'),key,String(v),String(window.nativeControlValue.get(this.localName+'/'+key).call(this))]);
      }
      prop.set.call(this,v);
      if(i>=0){if(applying)changed(i,read(this));else seen[i]=read(this);}
    }});
  }
  function restoreNow() {
    if (!back||!prior)return;
    applying=true;
    try{nodes.forEach((n,i)=>{
      if(n.type==='checkbox')n.checked=prior[i]==='true';else n.value=prior[i];
    });}finally{applying=false;}
  }
  function phase(name) {
    beginTask('phase/'+name);
    const begin=state.edits.length;
    if(restore===name)restoreNow();
    sample();
    if(state.edits.length-begin>1)state.simultaneous.push([begin,state.edits.length-begin]);
    state.phases[name]=shown();
    if(name==='timer2' && back || name==='show' || name==='dom')boundary();
  }
  const listen=(target,type,fn)=>target.addEventListener(type,fn,true);
  for(const type of ['pointerdown','keydown','beforeinput','compositionstart','compositionend'])
    listen(window,type,boundary);
  listen(window,'load',e=>{if(e.target===document)boundary();});
  window.silentEvent=e=>{
    events.push(e.type);
    if(e.type==='input'){
      beginTask('suppressed input/'+(state.steps.length-1));
      const i=nodes.indexOf(e.target);
      if(i>=0){const value=read(nodes[i]);events.push(['offered',i,value]);changed(i,value);}
      if(back&&restore==='afterInput')setTimeout(()=>phase('afterInput'));
    }
  };
  window.recordInput=e=>{
    const i=nodes.indexOf(e.target);
    if(i<0)return;
    beginTask('native input/'+(state.steps.length-1));
    const value=read(nodes[i]);
    if(nativeAct)events.push(['offered',i,value]);
    changed(i,value);boundary(e);
  };
  const action=name=>{
    boundary();
    const values=shown();
    state.gestures.push(name+'='+(reads??controls.flatMap(([,reader],i)=>reader?[i]:[])).map(i=>values[i]).join(','));
    if(name==='clear' && clear>=0)anchors[clear]=state.left[clear]='';
  };
  listen(window,'click',e=>{
    if(press!==undefined&&e.target.closest('input,select')===nodes[press])action('tap');
    const name=e.target.closest('button')?.dataset.testid;
    if(name==='save'||name==='clear')action(name);
  });
  listen(window,'keydown',e=>{
    if(e.key==='Enter'&&submit>=0&&e.target===nodes[submit]){enter=true;action('submit');}
  });
  listen(window,'submit',e=>{e.preventDefault();if(!enter)action('submit');enter=false;});
  listen(window,'keyup',()=>{enter=false;});
  if(submit>=0){
    const form=nodes[submit].form;
    const button=document.createElement('button');
    button.dataset.testid='native-sender';button.textContent='Submit';button.type='submit';
    button.style.cssText='position:fixed;right:4px;top:4px';
    document.documentElement.appendChild(button);
    form.id='submit-form';button.setAttribute('form',form.id);

  }
  for(const type of ['pointerdown','pointerup','click','keydown','input','submit','compositionstart','compositionend'])listen(window,type,e=>{
    if(nativeAct)events.push([type,e.target.closest?.('[data-testid]')?.dataset.testid,e.key,e.target.localName]);
  });
  window.beforeAct=(a,suppress)=>{
    beginTask('act/'+state.steps.length);events=[];
    if(a[0]==='button')nodes[submit].form.id='submit-form';
    sample();state.steps.push([a,shown(),null,[document.readyState,!!window.arrived,nodes.some(n=>!!n._control)]]);nativeAct=true;state.suppress=suppress;
  };
  window.afterAct=()=>{
    nativeAct=false;state.suppress=false;
    // An unread discrete control can settle in the control's own native event.
    const step=state.steps.at(-1), i=step[0][1];
    if(i!==undefined && !controls[i][1])state.left[i]=read(nodes[i]);
    step[2]=shown();
    const [name,index,value]=step[0], hit=(type,id)=>events.some(e=>Array.isArray(e)&&e[0]===type&&(id===undefined||e[1]===id));
    const field='f'+index;
    const ok=name==='assign'?events.includes('assignment'):
      name==='type'||name==='silent'?hit('input',field)||name==='type'&&value===''&&step[1][index]===''&&events.some(e=>e[0]==='keydown'&&e[1]===field&&e[2]==='Backspace')||name==='silent'&&(events.includes('assignment')||events.includes('input')):
      name==='enter'?hit('keydown','f'+submit)&&hit('submit'):
      name==='button'?hit('submit'):name==='key'?hit('keydown',field):
      name==='start'||name==='end'?hit(name==='start'?'compositionstart':'compositionend',field):
      name==='pointer'?hit('click',field)||hit('input',field):hit('click',['check','tap'].includes(name)?field:name);
    if(!ok)throw Error('Dropped act '+JSON.stringify(step[0])+' events '+JSON.stringify(events));
    const offered=events.some(e=>Array.isArray(e)&&e[0]==='offered'&&e[1]===index&&e[2]===value);
    if((name==='silent'||name==='type')&&!offered&&step[2][index]!==value&&step[2][index]!==normalized(index,value))
      throw Error('Edit did not show its value '+JSON.stringify(step[0]));
    step.push(events);

  };
  window.assignBatch=(i,values)=>{
    beginTask('assignment/'+(state.steps.length-1));
    for(const entry of values){
      const [field,value]=Array.isArray(entry)?entry:[i,entry];
      window.assignSilently(field,value);
    }
  };
  window.assignSilently=(i,v)=>{
    events.push('assignment');
    applying=true;
    try{nodes[i].value=v;events.push(['offered',i,read(nodes[i])]);}finally{applying=false;}
  };
  window.restoreBound=()=>{
    if(paced){window.advanceBound=phase;return;}
    setTimeout(()=>phase('bound'),245);
    setTimeout(()=>phase('afterBound'),265);
  };
  listen(document,'DOMContentLoaded',()=>{
    phase('dom');
    setTimeout(()=>{phase('timer1');setTimeout(()=>phase('timer2'));});
  });
  function returned(){
    const send=(path,frame)=>navigator.sendBeacon(path,JSON.stringify(frame));
    const frame=window.readFrame();
    if(resume&&state.persisted){
      const name=resume[0],enter=name==='enter';
      const target=enter?nodes[submit]:by(name==='button'?'native-sender':name);
      if(enter)target.focus();
      const bounds=target.getBoundingClientRect();
      frame.resumePoint=[bounds.x+Math.min(3,bounds.width/2),bounds.y+bounds.height/2];
      const once={capture:true,once:true};
      window.addEventListener(enter?'keydown':'pointerdown',()=>window.beforeAct(resume,false),once);
      window.addEventListener(enter?'keyup':'click',()=>setTimeout(()=>{
        window.afterAct();send('/resumed',window.readFrame());
      }),once);
    }
    send('/returned',frame);
  }
  listen(window,'pageshow',e=>{phase('show');state.persisted=e.persisted;if(sessionStorage.returning)setTimeout(returned);});
  window.readFrame=()=>{
    sample();
    const trace=id=>by(id).textContent.split(';').filter(Boolean);
    return {...state,quietReads:window.quietReads,propertyReads:{...window.propertyReads},writePhases,left:state.left.map((value,i)=>state.edits.includes(i+'='+value)?normalized(i,value):value),cohorts:[...cohorts,...(first<state.edits.length?[[first,state.edits.length-first]]:[])],anchors:anchors.slice(),pending:pending.slice(),shown:shown(),model:controls.map((_,i)=>by('m'+i).textContent),
      actions:trace('calls'),deliveries:deliveries().slice(),
      adoption:{focus:document.activeElement?.dataset.testid??document.activeElement?.localName,
        controls:nodes.map((n,i)=>[n===by('f'+i),n.disabled,n.readOnly??null,
          n.type==='checkbox'?n.defaultChecked:n.localName==='select'?[...n.options].map(o=>o.defaultSelected):n.defaultValue,
          n.selectionStart??null,n.selectionEnd??null]),writes},
      globals:[window.mark,window.choiceInput].map(n=>n===window.originalHelper)};
  };
  phase('loading');
}
