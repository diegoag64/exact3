const keptRows=Object.create(null);
let keptVersion=0,keptTurn;
const keptVisits=()=>nav.tabs.flatMap(t=>t[1]);
function keptBegin(){
  return keptTurn=[keptTurn,keptVersion,[]];
}
function keptFinish(frame=keptTurn,refused=false){
  if(!frame)return;
  const [parent,version,undo]=frame;
  if(refused){
    for(let i=undo.length;i--;)undo[i]();
    keptVersion=version;
  }else if(parent)for(const change of undo)parent[2].push(change);
  keptTurn=parent;
}
function keptSet(id,row){
  const old=keptRows[id];
  keptTurn?.[2].push(()=>old?keptRows[id]=old:delete keptRows[id]);
  keptRows[id]=row;
  keptVersion++;
}
function keptLoad(id,from=id){
  /*kept-work{*/$work.keptReads=($work.keptReads||0)+1;/*}else{*//*}kept-work*/
  const row=current().kept?.[from];
  if(Array.isArray(row)&&row.length<=keptWidth)
    keptSet(id,/*kept-bounds{*/keptBounds(row.slice())/*}else{*/row/*}kept-bounds*/);
}
function keptCopy(){
  const kept={};
  for(const [id] of keptVisits()){
    const row=keptRows[id]||[];
    /*kept-work{*/$work.keptRows=($work.keptRows||0)+1;$work.keptSlots=($work.keptSlots||0)+row.length;/*}else{*//*}kept-work*/
    kept[id]=row;
  }
  return kept;
}
function keptValue(slot,key,init,value){
  const position=routeOwn[slot],id=parseInt(JSON.parse(key)[routeDepth[slot]-1][1]),row=keptRows[id]||[];
  const writing=arguments.length===4,had=position in row;
  if(!writing){
    if(had)return row[position];
    value=/*kept-initializer{*/init?init():/*}else{*//*}kept-initializer*/read()[slot];
  }
  if(!had||!Object.is(row[position],value)){
    const next=row.slice();next[position]=value;
    keptSet(id,next);
    /*kept-work{*/$work.keptEdits=($work.keptEdits||0)+next.length;/*}else{*//*}kept-work*/
    /*kept-bindings{*/if(writing&&!cacheEqual(row[position],value))bindingVersions[slot]++;/*}else{*//*}kept-bindings*/
  }
  return value;
}
/*startup{*/function keptOpen(start){/*}else{*//*}startup*/if(nav===start.router)for(const [id] of keptVisits())keptLoad(id);/*startup{*/}/*}else{*//*}startup*/
