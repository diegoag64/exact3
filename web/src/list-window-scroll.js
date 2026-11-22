function windowScrollEvent(state){
  const {node,port,slots,rows}=state;
  const top=port===node?node.getBoundingClientRect().top+node.clientTop:0;
  const bottom=top+port.clientHeight;
  let key=null,within=0,index=Infinity;
  for(const [i,slot]of slots){
    if(i>=index)continue;
    const rect=slot.firstElementChild?.getBoundingClientRect();
    if(!rect?.height||rect.top>=bottom||rect.bottom<=top)continue;
    const item=windowItemKey(rows[i].key);
    key=String(JSON.parse(item.slice(0,item.lastIndexOf(':'))));
    within=top-rect.top;
    index=i;
  }
  return {target:port,firstVisibleKey:key,firstVisibleOffset:within,stopPropagation(){}};
}
