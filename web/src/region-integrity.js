export function regionLoader(verify){
  const modules=new Map();
  return path=>{
    const integrity=regionIntegrity[path];
    if(typeof integrity!=='string')return Promise.reject(Error('Unknown region module: '+path));
    if(!modules.has(path)){
      const load=verify(path,integrity).catch(error=>{
        modules.delete(path);
        throw error;
      });
      modules.set(path,load);
    }
    return modules.get(path);
  };
}
