function routeInput(raw,owner){/*action*/turn(()=>{nav=routeMove('go',nav,raw)});}
navigation.addEventListener('navigate',event=>{
  if(publishing||!r.isConnected||!event.canIntercept||event.hashChange||event.downloadRequest!==null||!['push','replace'].includes(event.navigationType))return;
  const anchor=event.sourceElement?.closest('a');
  if(anchor&&(anchor.hasAttribute('target')||anchor.hasAttribute('download')))return;
  /*owner*/
  const url=new URL(event.destination.url);if(url.origin!==location.origin)return;
  let destination;try{destination=routeURL(url.pathname+url.search).url;}catch(error){event.preventDefault();routeInput(url.pathname+url.search,owner);return;}
  event.intercept({handler(){traversing=true;try{routeInput(destination,owner);}finally{traversing=false;}}});
});
