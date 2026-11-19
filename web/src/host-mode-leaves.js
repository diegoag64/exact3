const hostModeEntries=new WeakMap();
function hostModeChanged(leaves){
  let changed=false;
  for(const [node,entry,row] of leaves){
    if(!entry||!r.contains(node))continue;
    const {children,...own}=row, fields=JSON.stringify(own);
    changed ||= fields!==entry.fields;
    hostModeEntries.set(row,Object.assign(entry,{fields,row}));
  }
  return changed;
}
