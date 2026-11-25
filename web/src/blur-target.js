function blurActive(id){
  const doc=r.ownerDocument,node=doc.activeElement;
  if(node&&node!==doc.body&&r.contains(node)&&(id===undefined||node.id===id))node.blur?.();
}
