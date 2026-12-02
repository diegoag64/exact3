import {quietFailures} from './quiet.mjs';
// The controls supply the expected values. The authored actions record their
// arguments and slots in the published document.
function matchesBatch(expected,actual,required) {
  // A read exposes a vector. It cannot order changes in different fields
  // before that read, but each field's own observations remain ordered.
  const fields=new Set(expected.map(value=>value.split('=')[0]));
  if(actual.some(value=>!fields.has(value.split('=')[0])))return false;
  for(const field of fields){
    const same=v=>v.startsWith(field+'=');
    const got=actual.filter(same);
    let at=new Set([0]);
    expected.forEach((value,i)=>{
      if(!same(value))return;
      const next=new Set(required[i]===false?at:[]);
      for(const k of at)if(got[k]===value)next.add(k+1);
      at=next;
    });
    if(!at.has(got.length))return false;
  }
  return true;
}
function deliveredInOrder(edits,deliveries,batches,required) {
  const groups=new Map(batches);
  let positions=new Set([0]);
  for(let i=0;i<edits.length;){
    const n=groups.get(i)||1, next=new Set();
    const available=edits.slice(i,i+n), needed=required?.slice(i,i+n)??[];
    for(const start of positions)for(let end=start;end<=Math.min(start+n,deliveries.length);end++)
      if(matchesBatch(available,deliveries.slice(start,end),needed))next.add(end);
    positions=next;
    i+=n;
  }
  return positions.has(deliveries.length);
}
export function judge(frame, observable=false) {
  const {gestures,actions,edits,deliveries,simultaneous=[],left,shown,model,
    errors,idle,reference,required,anchors,pending,cohorts}=frame;
  const failures=[];
  function compare(law,expected,actual){
    if(JSON.stringify(expected)!==JSON.stringify(actual))failures.push({law,expected,actual});
  }
  compare('L1',gestures,actions);
  if(errors?.length)failures.push({law:'L1 exception',actual:errors});
  if(!deliveredInOrder(edits,deliveries,observable&&cohorts||simultaneous,observable?required:undefined))
    failures.push({law:'L2',expected:edits,actual:deliveries});
  const settled=shown.map((value,i)=>{
    const row=observable&&pending?.[i];
    if(row&&row.value===value&&model[i]===anchors[i]&&
      !deliveries.slice(row.delivered).includes(i+'='+value))return anchors[i];
    return value;
  });
  compare('L3 model',settled,model);
  compare('L3 control',left,shown);
  if(idle)failures.push(...quietFailures(frame,reference));
  return failures;
}

export function strictEvidence(frame,strict){
  const events=[];
  for(const [at,n] of frame.cohorts){
    const changes=frame.edits.slice(at,at+n);
    const tasks=frame.tasks.slice(at,at+n);
    const optional=frame.required.slice(at,at+n).map((value,i)=>value===false?i:-1).filter(i=>i>=0);
    if(optional.length||new Set(changes.map(s=>s.split('=')[0])).size>1){
      events.push({changes,tasks,optional,next:frame.boundaries.find(([end])=>end>=at+n)??null});
    }
  }
  const terminal=frame.pending.flatMap((row,field)=>row?[{field,value:row.value,task:frame.tasks[row.at]}]:[]);
  if(strict.some(f=>!['L2','L3 model'].includes(f.law))||!events.length&&!terminal.length)
    throw Error('A strict disagreement has no unobserved change or unordered observation');
  return {events,terminal};
}
