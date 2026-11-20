let confirmed,removed=[];$work.retirementVisits=0;
function routeRetire(value){
  removed=[];
  if(confirmed&&confirmed!==value){
    const live=new Set();
    /*tabs{*/for(const [,stack] of value.tabs)/*}else{*//*}tabs*/
      for(const [id] of /*tabs{*/stack/*}else{*/value.stack/*}tabs*/){$work.retirementVisits++;live.add(id);}
    /*tabs{*/for(const [,stack] of confirmed.tabs)/*}else{*//*}tabs*/
      for(const [id] of /*tabs{*/stack/*}else{*/confirmed.stack/*}tabs*/){$work.retirementVisits++;if(!live.has(id))removed.push(id);}
  }
  confirmed=value;
}
r.routeCheck={move:(op,raw)=>turn(()=>{nav=routeMove(op,nav,raw)}),entry:routeEntry,frame(){const [visit,,url]=routeTop();return {entry:routeEntry,url,visits:/*tabs{*/nav.tabs.flatMap(t=>t[1].map(e=>[e[0],e[2]]))/*}else{*/nav.stack.map(e=>[e[0],e[2]])/*}tabs*/,visit,removed:removed.splice(0),requests:work.slice(),cancelled:[...new Set(cancelled)].sort((a,b)=>a-b),deliveries:deliveries.map(({ticket,verdict})=>({ticket,verdict}))};},async wait(ticket){for(let n=0;n<1000&&!deliveries.some(d=>d.ticket===ticket);n++)await new Promise(resolve=>setTimeout(resolve,1));},reply(ticket,reply){return complete(capabilities.find(c=>c.ticket===ticket),reply);}};
