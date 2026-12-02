const staged=new Map(),readers=new Map();
function drain(refused){
  const log=r._log||[];
  /*control.clear*/
  const focus=document.activeElement;
  const jobs=new Map([...staged].sort(([a],[b])=>(a===focus)-(b===focus)));
  function queueEdit(n,row,entry){
    jobs.delete(n);
    row.last=entry;
    jobs.set(entry,()=>{
      const last=row.last===entry,p=last&&row.p.value===entry[1]?row.p:{value:entry[1]};
      if(last&&n===focus)n._replay=false;
      row.run(refused,p);
    });
  }
  for(const entry of log){
    const [n,e]=entry;
    /*control.choice*/
    if(typeof e==='string'){
      const row=readers.get(n);
      if(row)queueEdit(n,row,entry);
    }else if(e instanceof Event&&e.isTrusted){
      const action=acts.get(n);
      if(action)jobs.set(entry,()=>{if(!refused)action.call(n,e);});
    }
  }
  if(readers.get(focus)?.last)focus._replay=true;
  try{for(const run of jobs.values())run(refused);}
  finally{/*control.declined*/
    if(focus?._replay)focus._replay=false;staged.clear();readers.clear();acts.clear();}
}
