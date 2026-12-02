/*control.list*/
function controlAdopt(n,value,shape){
  n.model=value;
  const p=controlRead(n),queue=run=>/*control.queue*/;
  /*control.discrete*/
  const disabled=n.matches(':disabled,[inert],[inert] *'),cold=p.value===n.defaultValue||disabled/*control.reader*/;
  const held=!cold&&/*control.held-reader*/n===document.activeElement;
  /*control.capture*/
  const deliver=(refused,p)=>{
    if(refused){if(n.composing)n._heard=p.value;return;}
    /*control.input*//*control.change*//*control.offer*/
  };
  /*control.samples*/
  if(p.value===value){if(n.composing)n._heard=value;return;}
  if(held){n._hold=p;/*control.release*/}
  if(cold/*control.unread*/){
    /*control.writable*/
    /*control.bound*/queue(()=>controlRepair(n,true));
    return;
  }
  /*control.remember*/
  queue(refused=>deliver(refused,p));
}
/*control.drain*/
