function setMode(axis,value){
  if(typeof axis!=='string'||typeof value!=='string')throw Error('setMode requires an axis and a value by name');
  const prefix=axis+'=',word=prefix+value,base=modeDraft.split(' '),index=base.findIndex(w=>w.startsWith(prefix));
  if(index>=0)base[index]=word;
  const next=base.join(' ');
  if(index<0||!modeWords.includes(next))throw Error('setMode requires a declared axis and value: '+word);
  modeDraft=next;
}
