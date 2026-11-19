if(input){
  n._shown=p;
  if(n._change){p.edit=n._edit;controlOffer(n,p);}
}else if(change){
  if(n._offer)controlOffer(n,null);else n._shown=p;
}
