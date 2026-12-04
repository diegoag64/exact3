function regionFallback({signal,destination:{url},navigationType},error){
  if(!signal.aborted){
    regionState.native=true;
    try{
      if(location.href===url)location.reload();
      else location[navigationType==='replace'?'replace':'assign'](url);
    }finally{regionState.native=false;}
  }
  throw error;
}
