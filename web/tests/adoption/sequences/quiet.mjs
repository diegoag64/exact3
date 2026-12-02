// Replaying a quiet history may move ordinary adoption between the opening timer
// and pageshow. A property change or an extra setter is always observable.
export function quietFailures(frame,reference){
  if(!reference)return [{law:'L4 reference',expected:'a captured document'}];
  const failures=[];
  const compare=(law,left,right)=>{
    if(JSON.stringify(left)!==JSON.stringify(right))failures.push({law,expected:left,actual:right});
  };
  for(const name of ['actions','deliveries','shown','model','globals','adoption'])
    compare('L4 '+name,reference[name],frame[name]);
  const back=frame.back==='recreated';
  for(const [i,writes] of frame.writePhases.entries()){
    const old=reference.writePhases[i], discrete=['checkbox','label','range','select'].includes(frame.shape.controls[i][0]);
    const phase=s=>back&&['task','publication','pageshow'].includes(s)?'opening':s;
    compare('L4 property writes',old.map(([at,...values])=>[phase(at),...values]),writes.map(([at,...values])=>[phase(at),...values]));
    for(const [j,[at,key,value,before]] of writes.entries()){
      if(at==='pageshow'&&old[j]?.[0]!=='pageshow'&&!(back&&discrete&&value===before))
        failures.push({law:'L4 pageshow write',actual:[i,key,value,before]});
    }
  }
  const tally=reads=>{
    const counts=new Map();
    for(const [phase,field,key,cause] of reads){
      const id=field+'/'+key;
      const row=counts.get(id)??{counts:{},other:[]};
      counts.set(id,row);
      row.counts[cause]=(row.counts[cause]??0)+1;
      if(cause==='other')row.other.push(phase);
    }
    return counts;
  };
  const expected=tally(reference.reads), actual=tally(frame.quietReads);
  for(const field of new Set([...expected.keys(),...actual.keys()])){
    const empty={counts:{},other:[]},a=actual.get(field)??empty,b=expected.get(field)??empty;
    compare('L4 unclassified reads '+field,b.other,a.other);
    for(const cause of new Set([...Object.keys(a.counts),...Object.keys(b.counts)])){
      const delta=(a.counts[cause]??0)-(b.counts[cause]??0);
      if(!delta)continue;
      // A property already captured on return can replace one read at adoption
      // or repair. The parser and pageshow each get one history observation.
      const least=back&&['adopt','repair','history repair'].includes(cause)?-1:0;
      let most=0;
      if(['DOMContentLoaded','load','pagehide'].includes(cause))most=1;
      if(back){
        if(['recorder handoff','restoration sample','capture before adoption','pageshow write guard'].includes(cause))most=1;
        if(['history wake','history repair','publish'].includes(cause))most=2;
      }
      if(delta<least||delta>most)failures.push({law:'L4 '+cause+' reads',field,expected:[least,most],actual:delta});
    }
  }
  return failures;
}
