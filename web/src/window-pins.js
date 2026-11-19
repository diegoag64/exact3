const modePins=new Map();
function mountPin(node,table){
  if(modeTurn&&modePins.has(node))(modeTurn.dirty??=new Set()).add(node);
  else{
    paintPin(node,table,tupleIndex(modeTurn?.undo??modeTuple));
    if(modeTurn&&!r.contains(node))(modeTurn.mounts??=[]).push(node);
  }
  modePins.set(node,table);
}
function prunePins(mode){
  for(const node of mode.mounts||[])if(!r.contains(node))modePins.delete(node);
}
function dropPins(node){
  modePins.delete(node);
  for(const pin of node.querySelectorAll?.('[data-exact-mode]')||[])modePins.delete(pin);
}
function paintPin(node,table,tuple){
  const word=pinWord(table,tuple);
  if(node.getAttribute('data-exact-mode')!==word)node.setAttribute('data-exact-mode',word);
}
function paintPins(nodes,word){
  if(!nodes)return;
  const tuple=tupleIndex(word);
  for(const node of nodes)if(modePins.has(node))paintPin(node,modePins.get(node),tuple);
}
