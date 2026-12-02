function textSync(n,early){
  const p=controlRead(n),cold=early&&p.value===n.defaultValue;
  /*control.samples*/
  if(p.value!==n.model&&(early||p.value!==n._hold?.value)){
    if(early&&!cold&&n===document.activeElement)textHold(n,p);
    if(cold)controlRepair(n);
    else /*control.guard*//*control.deliver*/
  }
}
