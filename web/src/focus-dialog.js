function prepareBrowserDialogs(){
  for(const effect of browserCommands)if(effect[0]===openBrowserDialog){
    const id=effect[1],node=r.querySelector('#'+CSS.escape(id));
    if(!node||typeof node.showModal!=='function')throw Error('showModal target '+id+' needs a live dialog');
    effect[1]=node;
  }
}
function openBrowserDialog(node){
  if(r.contains(node)&&!node.open)node.showModal();
}
