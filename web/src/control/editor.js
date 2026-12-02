function controlEditor(n){
  /*control.ime*/
  if(n._editor)return;n._editor=true;
  /*control.editor-input*/
  n.addEventListener('compositionstart',()=>{
    if(/*control.gone-start*/)return;
    n.composing=true;/*control.hold-start*//*control.prior*/
  });
  function finish(e){
    if(!n.composing)return;
    if(/*control.gone-end*/){n.composing=false;/*control.clear-prior*/return;}
    /*control.hold-end*//*control.commit*/
    n.composing=false;
    /*control.debt*//*control.settle*//*control.end-mark*/
  }
  n.addEventListener('compositionend',finish);
  n.addEventListener('focusout',()=>{if(!document.hidden)finish({type:'compositionend',stopPropagation(){}});});
  /*control.hold-events*/
  /*control.blur*/
}
