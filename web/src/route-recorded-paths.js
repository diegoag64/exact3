function publicPath(path){
  return !path.some(key=>privateKey.test(key));
}
const routePaths=new Map();
function routeSavePaths(fields){
  const key=historyEntry().key;
  routePaths.set(key,{...routePaths.get(key),...fields});
  const {focus/*route-scroll{*/,scroll/*}else{*//*}route-scroll*/}=fields;
  if(focus&&!publicPath(focus))fields={...fields,focus:[],focusVisit:null,focusFrame:null};
  /*route-scroll{*/if(scroll)fields.scroll={...scroll,nodes:scroll.nodes.filter(([path])=>publicPath(path))};/*}else{*//*}route-scroll*/
  writeRecord(fields);
}
function routePresentation(){
  return Object.assign(Object.create(current()),routePaths.get(historyEntry().key));
}
