const modeTrace=r.sessionHost.styleTrace;
r.sessionHost.styleTrace=function(id,property){
  const trace=modeTrace.call(this,id,property), nodes=r.querySelectorAll('[data-site]');
  for(const row of trace){
    if(row.origin.kind!=='token')continue;
