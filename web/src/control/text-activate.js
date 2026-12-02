function textSync(nodes){
  const active=document.activeElement,rows=[];
  for(const n of nodes)if(n._control/*control.bound*/){
    const p=controlRead(n);/*control.consumed*/
    if(p.value!==n.model/*control.held*/)rows.push([n,p]);
  }
  for(const [n,p]of rows.sort(([a],[b])=>(a===active)-(b===active))){
    /*control.repair*/controlRun(n,{},n._input,p);
  }
}
