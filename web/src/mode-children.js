function pinChildren(node,row){
  const {pins}=row,before=node._row,remount=before?.children?.length!==row.children?.length;
  if(!remount&&pins===before?.pins)return;
  const mounted=remount||!node._pins?node._pins=new Map(Array.from(node.children,child=>[child.dataset.k,child])):node._pins;
  for(let i=0;i<pins.length;i++){
    const [key,tuple]=pins[i];
    if(!remount&&tuple===before?.pins?.[i][1])continue;
    const child=mounted.get(key);
    if(child&&child.getAttribute('data-exact-mode')!==tuple)child.setAttribute('data-exact-mode',tuple);
  }
}
