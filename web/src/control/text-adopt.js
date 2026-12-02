function textEarly(n,p,read,refused){
  if(n.composing)n._heard=p.value;
  if(refused)return;
  const result=read.call(n,{target:p,stopPropagation(){}});
  if(result!=='CommitRefused'&&n._hold===p&&/*control.accepted*/)n._hold=false;
  /*control.live*/controlRepair(n);
}
