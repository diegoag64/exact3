import {readFileSync,writeFileSync} from 'node:fs';

// Classify by observable disagreement. A missing edit and an invented edit can
// coexist. Preserve both when reducing a witness.
export function kinds({r,shape,frame,failures}) {
  const result=new Set();
  for(const {law,expected,actual} of failures){
    if(law==='L1 exception'){result.add('L1 submit during adoption');continue;}
    if(law==='L4'){
      if(expected?.adoption && JSON.stringify(expected.adoption)!==JSON.stringify(actual.adoption)){
        if(r.quietDeparture && expected.adoption.writes.some((v,i)=>JSON.stringify(v)!==JSON.stringify(actual.adoption.writes[i]))){
          expected.adoption.writes.forEach((v,i)=>{
            if(JSON.stringify(v)===JSON.stringify(actual.adoption.writes[i]))return;
            const kind=shape.controls[i][0];
            result.add('L4 quiet recreated '+(['text','password'].includes(kind)?'editor':'choice')+' write');
          });
        }else result.add('L4 quiet adoption');
      }
      if(!expected?.adoption || JSON.stringify(expected.globals)!==JSON.stringify(actual.globals))result.add('L4 idle publication');
      continue;
    }
    if(law==='L1'){
      if(expected.length!==actual.length)result.add('L1 gesture count');
      for(let i=0;i<Math.min(expected.length,actual.length);i++){
        if(expected[i]===actual[i])continue;
        const act=frame.steps.filter(([[op]])=>['save','clear','button','enter'].includes(op))[i];
        const at=frame.steps.indexOf(act);
        const earlier=r.acts.slice(0,at);
        const readers=shape.controls.filter(([,read])=>read);
        const cleared=readers.findIndex(([k])=>k==='text'||k==='password');
        const values=s=>s.slice(s.indexOf('=')+1).split(',');
        if(cleared>=0 && at<r.arrive && earlier.some(([op])=>op==='clear') &&
          values(actual[i])[cleared]==='' && values(expected[i])[cleared]!=='')result.add('L1 gesture after queued clear');
        result.add('L1 '+(r.back==='recreated'?'recreated ':'')+(at<r.arrive?'queued':'live')+' gesture');
      }
    }else if(law==='L2'){
      const minus=(a,b)=>{
        const remaining=b.slice();
        return a.filter(v=>{
          const i=remaining.indexOf(v);
          if(i<0)return true;
          remaining.splice(i,1);return false;
        });
      };
      const missing=minus(expected,actual), extra=minus(actual,expected);
      if(!missing.length&&!extra.length)result.add('L2 order');
      for(const [which,items] of [['missing',missing],['extra',extra]])for(const entry of items){
        const [i,v]=entry.split('=');
        const k=shape.controls[Number(i)]?.[0];
        const kind=k==='password'?'text':k==='label'?'checkbox':k;
        const detail=which==='extra'?(expected.includes(entry)?'duplicate':['a','false','1'].includes(v)?'default':'unchosen'):which;
        const ops=r.acts.filter(a=>a[1]===Number(i)).map(a=>a[0]);
        const origin=ops.length?(ops.every(x=>x==='silent')?'silent':ops.every(x=>x==='start'||x==='end')?'composition':'input'):'restoration';
        result.add(['L2',detail,kind,origin].join(' '));
      }
    }else{
      for(let i=0;i<expected.length;i++)if(expected[i]!==actual[i]){
        const [k,reader]=shape.controls[i];
        result.add(law+' '+(reader?'':'unread ')+(k==='label'?'checkbox':k==='password'?'text':k));
      }
    }
  }
  return [...result];
}
const cost=t=>[t.r.acts.length+t.shape.controls.length,t.r.acts.length,
  t.r.back==='load'?0:1,Number(t.shape.large),t.shape.actions.length];
function cheaper(a,b){
  const x=cost(a),y=cost(b);
  for(let i=0;i<x.length;i++)if(x[i]!==y[i])return x[i]<y[i];
  return false;
}
function reductions({r,shape}){
  const candidates=[];
  function omit(removed,at=-1){
    const keep=(a,j)=>!removed.includes(j)&&!(at>=0 && a[1]===at);
    const acts=r.acts.filter(keep).map(([op,i,...rest])=>i===undefined?[op]:[op,i>at&&at>=0?i-1:i,...rest]);
    const controls=shape.controls.filter((_,i)=>i!==at);
    const actions=shape.actions.filter(a=>a!=='submit'||controls.some(([k])=>['password','text'].includes(k)));
    if(!actions.length||acts.some(([op])=>['enter','button'].includes(op)&&!actions.includes('submit')))return;
    const count=k=>r.acts.slice(0,k).filter(keep).length;
    candidates.push({r:{...r,acts,arrive:count(r.arrive),split:count(r.split),...(r.resume===undefined?{}:{resume:count(r.resume)})},shape:{...shape,controls,actions}});
  }
  if(r.back!=='load')candidates.push({r:{...r,back:'load'},shape});
  if(shape.large)candidates.push({r,shape:{...shape,large:false}});
  for(const name of shape.actions)if(shape.actions.length>1&&!r.acts.some(([op])=>
    name===op || name==='submit'&&['enter','button'].includes(op))){
    candidates.push({r,shape:{...shape,actions:shape.actions.filter(a=>a!==name)}});
  }
  r.acts.forEach((_,i)=>omit([i]));
  if(shape.controls.length>1)shape.controls.forEach((_,i)=>omit([],i));
  return candidates;
}
if(import.meta.main){
  const [results,dest,previous]=process.argv.slice(2);
  const best=previous?JSON.parse(readFileSync(previous)): {};
  for(const [k,t] of Object.entries(best))if(!kinds(t).includes(k))delete best[k];
  const quietReferences=new Set(Object.keys(best).filter(k=>k.startsWith('L4')));
  for(const line of readFileSync(results,'utf8').trim().split('\n')){
    const t=JSON.parse(line);
    if(t.error)continue;
    for(const k of kinds(t))if(!quietReferences.has(k)&&(!best[k]||cheaper(t,best[k])))best[k]=t;
  }
  writeFileSync(dest+'.json',JSON.stringify(best,null,2)+'\n');
  const unique=new Map();
  for(const [k,t] of Object.entries(best)){
    if(k.startsWith('L4'))continue;
    for(const c of reductions(t))unique.set(JSON.stringify(c),c);
  }
  writeFileSync(dest+'-cases.json',JSON.stringify([...unique.values()].map((c,i)=>({...c,id:i})))+'\n');
}
