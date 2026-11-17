const deriveCache=new Map();
function derived(id,key,inputs,compute){const identity=id+'|'+key,old=deriveCache.get(identity);if(old&&inputs.length===old.inputs.length&&inputs.every((v,i)=>equal(v,old.inputs[i])))return old.value;const next=compute(),value=old&&equal(old.value,next)?old.value:next;deriveCache.set(identity,{inputs,value});return value;}
