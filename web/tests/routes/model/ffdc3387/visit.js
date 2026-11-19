const routeInitial=read();
restore(current().visitState||routeInitial);
function routeState(){const old=published?.stack,top=routeTop();if(!old||traversing||top[0]===old.at(-1)[0])return;const target=nav.stack.length<old.length&&routeTarget(top);restore(target?.[1]||routeInitial);return [nav,target?.[0]];}
