// Compare the serialized fields of changed rows and keep a stamp for retained children.
function hostModeStamp(rows, old, clean){
  if(clean&&old?.rows===rows)return old;
  const entries=rows.map((row,i)=>{
    const before=old?.entries[i];
    if(clean&&before?.row===row)return before;
    const {children,...own}=row, fields=JSON.stringify(own);
    const below=children&&hostModeStamp(children,before?.below,clean);
    if(before?.fields===fields&&before.below===below){before.row=row;return before;}
    return {row,fields,below};
  });
  if(old?.entries.length===entries.length&&entries.every((entry,i)=>entry===old.entries[i])){old.rows=rows;return old;}
  return {rows,entries};
}
const modeTrace=r.sessionHost.styleTrace;
r.sessionHost.styleTrace=function(id,property){
  const trace=modeTrace.call(this,id,property), nodes=r.querySelectorAll('[data-site]');
  for(const row of trace){
    if(row.origin.kind!=='token')continue;
    const node=nodes[row.node], tuple=node.closest('[data-exact-mode]')?.dataset.exactMode;
    if(!tuple)continue;
    const scheme=getComputedStyle(node).colorScheme, dark=scheme==='dark'||(scheme!=='light'&&matchMedia('(prefers-color-scheme: dark)').matches);
    const selected=hostSites[0].modes?.[row.origin.name]?.[tuple]?.[+dark];
    if(!selected)continue;
    const {candidates,winner,links}=selected;
    if(JSON.stringify(candidates[winner])!==JSON.stringify(links[0]))throw Error('Losing declaration claimed as token winner; rebuild development sites');
    row.origin.links=links;
    row.selection={candidates,winner,inputs:tuple.split(' ').map(word=>{const [axis,value]=word.split('=');return {kind:'mode',axis,value};})};
  }
  return trace;
};
