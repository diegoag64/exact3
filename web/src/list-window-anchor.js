function windowAnchor(node){
  const state=windowLists.get(node),rows=state?.rows;
  if(!rows?.length)return;
  const {port,rail,offsetAt,rowAt}=state,at=/*control.offset-read*/;
  const i=rowAt(at);
  if(at>=0&&rows[i])return [rows[i].key,at-offsetAt(i),i];
}
function windowOffset({next,keys,offsetAt},key,within,rows,i){
  if(rows===next)i=keys.get(key);
  else if(rows?.[i]?.key!==key)i=rows?.findIndex(row=>row.key===key);
  if(i>=0)return offsetAt(i)+within;
}
