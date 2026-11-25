let browserCommands;
const commitBrowserTurn=turn;
turn=(...args)=>{
  const previous=browserCommands, commands=[];
  browserCommands=commands;
  let result;
  try{result=commitBrowserTurn(...args);}
  finally{browserCommands=previous;}
  if(result==='Accepted'){
    for(const [apply,target,key] of commands)apply(target,key);
  }
  return result;
};
