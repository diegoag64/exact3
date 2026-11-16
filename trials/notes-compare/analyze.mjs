import {readFileSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import assert from 'node:assert/strict';
export function blocking(tasks,start,end){return tasks.filter(e=>e.startTime>=start&&e.startTime<end).reduce((n,e)=>n+Math.max(0,e.duration-50),0)}
export function spread(values){assert.ok(values.length&&values.every(Number.isFinite),'finite nonempty readings required');const a=[...values].sort((a,b)=>a-b);return {median:a.length%2?a[a.length>>1]:(a[a.length/2-1]+a[a.length/2])/2,min:a[0],max:a.at(-1),n:a.length}}
export function validate(rows,type){
  const failures=[];
  for(const side of ['exact2','exact3'])for(const profile of ['fast','slow'])for(const route of type==='loads'?['/','/notes/2']:[null]){
    const selected=rows.filter(r=>r.side===side&&r.profile===profile&&(route===null||r.route===route));
    if(selected.length!==15)failures.push(`${side} ${profile} ${route??''}: ${selected.length}/15`);
    for(const r of selected)if(r.error||r.errors?.length)failures.push(`${side} ${profile} ${r.repeat}: ${r.error??r.errors.join(';')}`);
    for(const field of type==='loads'?['fcp','lcp','content','tbt','longTasks','cls','scriptEvaluationMs']:['rowMs','saveRequestMs','saveAnsweredMs','backMs'])if(selected.some(r=>!Number.isFinite(r[field])))failures.push(`${side} ${profile} ${field}: missing reading`);
  }
  return failures;
}
export function summarize(dir){
  const read=name=>JSON.parse(readFileSync(join(dir,name+'.json'))),loads=read('loads'),interactions=read('interactions'),failures=[...validate(loads,'loads'),...validate(interactions,'interactions')],summary={failures,counts:{loads:loads.length,interactions:interactions.length},loading:[],interaction:[],memory:read('memory'),noScript:read('no-script')};
  if(failures.length)return summary;
  for(const side of ['exact2','exact3'])for(const profile of ['fast','slow']){
    for(const route of ['/','/notes/2']){const rows=loads.filter(r=>r.side===side&&r.profile===profile&&r.route===route);summary.loading.push({side,profile,route,...Object.fromEntries(['fcp','lcp','content','tbt','longTasks','scriptEvaluationMs','cls'].map(k=>[k,spread(rows.map(r=>r[k]))]))})}
    const rows=interactions.filter(r=>r.side===side&&r.profile===profile);summary.interaction.push({side,profile,...Object.fromEntries(['rowMs','saveRequestMs','saveAnsweredMs','backMs'].map(k=>[k,spread(rows.map(r=>r[k]))])),keyMs:spread(rows.flatMap(r=>r.keyMs)),keyTrialMedians:spread(rows.map(r=>spread(r.keyMs).median)),eventDuration:rows.flatMap(r=>r.events).length?spread(rows.flatMap(r=>r.events.map(e=>e.duration))):null});
  }
  return summary;
}
if(import.meta.main){const dir=process.argv[2]??'trials/notes-compare/raw',summary=summarize(dir);writeFileSync(join(dir,'summary.json'),JSON.stringify(summary,null,2)+'\n');console.log(JSON.stringify({pass:summary.failures.length===0,failures:summary.failures,...summary.counts}));if(summary.failures.length)process.exitCode=1}
