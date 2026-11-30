function controlEditor(n){
  if(n._editor)return;n._editor=true;
  /*control.editor-input*/
  n.addEventListener('compositionstart',()=>{
    if(n._retired||!r.contains(n))return;
    n.composing=true;/*control.hold-start*//*control.prior*/
  });
  n.addEventListener('compositionend',e=>{
    if(n._retired||!r.contains(n)){n.composing=false;/*control.clear-prior*/return;}
    /*control.hold-end*//*control.commit*/
    n.composing=false;
    /*control.debt*//*control.settle*//*control.end-mark*/
  });
  /*control.hold-events*/
  /*control.blur*/
}
