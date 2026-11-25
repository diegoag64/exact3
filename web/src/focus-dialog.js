function prepareBrowserDialogs(){
  for(const effect of browserCommands)if(effect[0]===openBrowserDialog){
    const id=effect[1],node=/*scoped-dialog{*/effect[2]?r.getRootNode().getElementById(id):/*}else{*//*}scoped-dialog*/r.querySelector('#'+CSS.escape(id));
    if(!node||typeof node.showModal!=='function'/*scoped-dialog{*/||effect[2]&&(!(node instanceof HTMLDialogElement)||!node.isConnected||!r.contains(node)||node.open||node.matches(':popover-open'))/*}else{*//*}scoped-dialog*/)throw Error('showModal target '+id+' needs a live dialog');
    effect[1]=node;
  }
}
function openBrowserDialog(node){
  if(r.contains(node)&&!node.open)node.showModal();
}
