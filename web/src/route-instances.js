let routeLocals=new Map(),routeSeen=new Set();
function routeLocal(slot,key){/*owner-kept{*/if(routeOwn[slot]!==undefined)return {value:keptValue(slot,key)};/*}else{*//*}owner-kept*/const identity=JSON.stringify([slot,JSON.parse(key||'[]').slice(0,routeDepth[slot])]);routeSeen.add(identity);if(!routeLocals.has(identity))routeLocals.set(identity,{value:read()[slot]});return routeLocals.get(identity);}
function routeWrite(slot,key,value){/*owner-kept{*/if(routeOwn[slot]!==undefined){keptValue(slot,key,null,value);return;}/*}else{*//*}owner-kept*/routeLocal(slot,key).value=value;}
