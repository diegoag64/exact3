let cacheUndo;
function cacheTrack(cache){
  const set=cache.set.bind(cache),remove=cache.delete.bind(cache);
  cache.set=(key,value)=>{save(key,value);return set(key,value)};
  cache.delete=key=>{save(key);return remove(key)};
  function save(key,value){if(cacheUndo){const old=cache.get(key);if(old!==value)cacheUndo.push([old===undefined?remove:set,key,old])}}
  return cache
}
function cacheRefuse(){if(cacheUndo)for(const [undo,key,value]of cacheUndo.reverse())undo(key,value);cacheUndo=null}
