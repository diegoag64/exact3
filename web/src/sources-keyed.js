function resourceKey(v){if(!['string','number','boolean'].includes(typeof v)||typeof v==='number'&&!Number.isFinite(v))throw Error('resource each key needs a string, finite number or bool');return JSON.stringify(v);}
function gather(f){const rows=f.members.map(i=>resources[i]);f.value=f.each?rows.map(r=>r.value):rows[0].value;f.pending=rows.some(r=>r.pending);f.failed=rows.some(r=>r.failed);f.failure=rows.find(r=>r.failed)?.failure||null;}
function gates(){
  let changed;
  do{changed=false;
    resources.forEach((f,family)=>{if(!f.entries)return;
      const old=f.members,order=[],seen=new Map();
      for(const [keyValue,item]of f.entries()){
        const key=resourceKey(keyValue);
        let index=seen.get(key);
        if(index===undefined){
          index=old.find(i=>!resources[i].gone&&resources[i].key===key);
          if(index===undefined){index=resources.findIndex(r=>r.family===family&&r.gone);if(index<0)index=resources.length;resources[index]={...f,entries:null,family,key,value:f.initial(),pending:false,failed:false,failure:null,active:null};changed=true;}
          seen.set(key,index);
          const row=resources[index],enabled=f.gate(item),args=f.args(item),signature=JSON.stringify(args);
          if(row.enabled!==enabled||enabled&&(row.signature!==signature||forced.has(family))){
            const force=forced.has(family)||row.enabled===false;
            row.enabled=enabled;row.signature=signature;row.failed=false;row.failure=null;row.pending=enabled;
            row.active=enabled?{resource:index,request:f.request(args),forced:force}:null;changed=true;
          }
        }
        order.push(index);
      }
      for(const index of old)if(!order.includes(index)){const row=resources[index];row.gone=true;row.active=null;row.pending=false;changed=true;}
      f.members=order;
      const before=JSON.stringify([f.value,f.pending,f.failed,f.failure]);gather(f);
      if(before!==JSON.stringify([f.value,f.pending,f.failed,f.failure]))changed=true;
    });
    forced.clear();
  }while(changed);
}
