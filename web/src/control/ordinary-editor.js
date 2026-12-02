function controlEditor(n){
  if(n._editor)return;n._editor=true;
  /*control.editor-input*/
  n.addEventListener('compositionstart',()=>{
    /*control.start-live*/
    n.composing=true;/*control.hold-start*//*control.prior*/
  });
  n.addEventListener('compositionend',e=>{
    /*control.end-live*/
    /*control.hold-end*//*control.commit*/
    n.composing=false;
    /*control.debt*//*control.settle*//*control.end-mark*/
  });
  /*control.blur*/
}
