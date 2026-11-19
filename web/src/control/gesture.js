function controlCancel(n){
  const edit=n._edit;controlRetire(n);n._cancel=edit;
  setTimeout(()=>{if(n._cancel===edit)n._cancel=undefined;if(r.contains(n)&&n._edit===edit)controlRepair(n)},0);
}
