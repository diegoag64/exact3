let routeLocals=new Map(),routeSeen=new Set();
function routeLocal(slot,key){const identity=JSON.stringify([slot,JSON.parse(key||'[]').slice(0,routeDepth[slot])]);routeSeen.add(identity);if(!routeLocals.has(identity))routeLocals.set(identity,{value:read()[slot]});return routeLocals.get(identity);}
function routeWrite(slot,key,value){routeLocal(slot,key).value=value;}
