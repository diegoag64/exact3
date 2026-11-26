let regionNative=false,regionEvaluation;
function regionCheckEvaluation(){
  if(regionEvaluation===undefined){
    try{eval('0');regionEvaluation=true;}catch{regionEvaluation=false;}
  }
  if(!regionEvaluation)throw Error('Region evaluation is unavailable');
}
function regionFallback(event,error){
  if(!event.signal.aborted){
    const url=event.destination.url;
    regionNative=true;
    try{
      if(location.href===url)location.reload();
      else if(event.navigationType==='replace')location.replace(url);
      else location.assign(url);
    }finally{regionNative=false;}
  }
  throw error;
}
