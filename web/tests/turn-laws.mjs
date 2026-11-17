// The fixture changes one independent input per action. A hidden list is
// brought current on show; no measured action reads its changed row count.
export function turnFailures(rows,sizes=[0,64,256,1024]){
  if(rows.length!==4*sizes.length||sizes.some(n=>['key','counter','tab','more'].some(action=>rows.filter(r=>r.n===n&&r.action===action).length!==1)))throw Error('one accepted reading per declared action and size required');
  const failures=[];
  for(const r of rows){
    const add=(law,detail)=>failures.push({law,n:r.n,action:r.action,detail});
    const allowed=r.action==='key'?1:r.action==='more'?2:0;
    if(Object.values(r.derives).reduce((a,b)=>a+b,0)>allowed||Object.values(r.derives).some(n=>n>1)||r.parses>(r.action==='more'?2*(r.n+1):0))add('derive',r.derives);
    if(r.bindings>(r.action==='key'?2:r.action==='counter'?1:r.action==='tab'?12:0))add('bindings',r.bindings);
    if(r.redundant||r.writes!==({key:1,counter:1,tab:4,more:0})[r.action])add('writes',{redundant:r.redundant,writes:r.writes});
    if(r.turns!==1)add('turns',r.turns);
    if(!(r.ms<100))add('time',r.ms);
  }
  for(const action of ['key','counter','tab'])for(const metric of ['bindings','parses','turns','cacheReads','compares','patchRows']){
    const group=rows.filter(r=>r.action===action);
    if(group.some(r=>r[metric]>group[0][metric]))failures.push({law:metric==='parses'?'derive':metric==='turns'?'turns':'bindings',action,detail:`${metric} grows with retained rows`});
  }
  return failures;
}
