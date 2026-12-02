const choices=r._before=new Map();
/*control.choice-values*/
const remember=n=>{
  const p=choice(n),v=p.checked??p.value;
  const last=choices.get(n)??initial(n);choices.set(n,v);
  if(v!==last)q.push([n,0,p]);
};
const sampleChoices=except=>{
  for(const n of r.querySelectorAll('/*control.targets*/'))if(n!==except)remember(n);
};
const mark=n=>{if(n)sampleChoices();return n;};
const choiceInput=e=>{
  const n=e.target;
  sampleChoices(n);
  if(e.isTrusted&&n.matches('/*control.targets*/'))remember(n);
};
