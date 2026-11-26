function regionFactory(code){
  const factory=eval(code);
  if(typeof factory!=='function')throw Error('Region response needs a callable factory');
  return factory;
}
/*literal{*/function regionLoad(name,signal){
  return regionViews.get(name)??fetch(regionPaths.get(name),{signal}).then(response=>{
    if(response.status!==200)throw Error('Region HTTP '+response.status);
    return response.text();
  }).then(regionFactory);
}
function regionPrepareView(name,factory,destination){
  const previous=nav,mode=traversing;
  let next,rows;
  try{
    traversing='link';
    nav=next=routeMove('go',nav,destination);
    rows=factory();
    if(!Array.isArray(rows))throw Error('Region view needs rows');
  }finally{nav=previous;traversing=mode;}
  return ()=>{
    regionCandidate=[name,rows];
    try{
      if(turn(()=>{nav=next;})!=='Accepted')throw turn.error;
      regionViews.set(name,factory);
    }finally{regionCandidate=null;}
  };
}
/*}else{*/function regionCode(path){
  return fetch(path).then(response=>{
    if(!response.ok)throw Error('Region HTTP '+response.status);
    return response.text();
  });
}
function regionLoad(name/*redirect{*/,fetchCode=regionCode/*}else{*//*}redirect*/){
  if(regionViews.has(name))return;
  if(!regionLoads.has(name)){
    const path=regionPaths[name];
    /*redirect{*/const hint=regionHints?.get(path),demand=()=>fetchCode(path).then(regionFactory);
    const load=hint?hint.then(regionFactory).catch(()=>{regionHints.delete(path);return demand();}):demand();
    /*}else{*/const load=regionCode(path).then(regionFactory);/*}redirect*/
    regionLoads.set(name,load.then(factory=>regionViews.set(name,factory)).finally(()=>regionLoads.delete(name)));
  }
  return regionLoads.get(name);
}
/*}literal*/
