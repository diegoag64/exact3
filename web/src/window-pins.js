const modePins=new Map();
function mountPin(node,table){
  modePins.set(node,table);
  paintMode(node,modeWords[table[modeWords.indexOf(modeDraft)]]);
}
function dropPins(node){
  modePins.delete(node);
  for(const pin of node.querySelectorAll?.('[data-exact-mode]')||[])modePins.delete(pin);
}
function paintModePins(){
  const tuple=modeWords.indexOf(modeTuple);
  for(const [node,table]of modePins)paintMode(node,modeWords[table[tuple]]);
}
