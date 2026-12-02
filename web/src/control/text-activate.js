function textSync(nodes){
  /*control.order*/
  for(const n of nodes)if(n._control/*control.bound*/){
    const p=controlRead(n);/*control.consumed*/
    if(p.value!==n.model/*control.held*/)/*control.queue*/
  }
  /*control.deliver*/
}
