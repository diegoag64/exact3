function windowItemKey(key){
  const path=key.match(/^n[0-9]+(.*)$/)?.[1];
  if(!path)return;
  return path[0]==='['?JSON.parse(path).at(-1)?.[1]:path.slice(path.indexOf(':')+1);
}
