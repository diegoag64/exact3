function controlEditor(n){
  if(n._editor)return;n._editor=true;
  /*control.editor-input*/
  n.addEventListener('compositionstart',()=>{
    n.composing=true;/*control.prior*/
  });
  n.addEventListener('compositionend',e=>{
    /*control.commit*/
    n.composing=false;
    /*control.debt*/
    /*control.settle*/
  });
  /*control.blur*/
}
