let regionNative,regionEvaluation;
function regionCheckEvaluation(){
  if(regionEvaluation===undefined){
    try{eval('0');regionEvaluation=true;}catch{regionEvaluation=false;}
  }
  if(!regionEvaluation)throw Error('Region evaluation is unavailable');
}
function regionFallback({signal,destination:{url},navigationType},error){
  if(!signal.aborted){
    regionNative=true;
    try{
      if(location.href===url)location.reload();
      else location[navigationType==='replace'?'replace':'assign'](url);
    }finally{regionNative=false;}
  }
  throw error;
}
