/*finite*/let hidden=false,verdict='Accepted',prepared,edits=[];
function write(i,v){edits.push([i,v]);}function turn(body){if(hidden)return 'OwnerGone';const saved=read();/*events.begin*//*scheme.begin*/edits=[];try{body();for(const[i,v]of edits)applyWrite(i,v);/*clock.prepare*//*turn.validate*/prepared=view();patch(r,prepared);/*clock.release*//*events.commit*//*scheme.release*/return verdict='Accepted';}catch(error){restore(saved);turn.error=error;/*events.refuse*//*scheme.abort*/return verdict='CommitRefused';}}
addEventListener('pagehide',event=>{if(!event.persisted){hidden=true;/*clock.retire*/}});
function adopt(parent,rows){/*control.adopt-rows*/node.dataset.k=row.key;/*control.adopt-style*/if(row.children)adopt(node,row.children);});}
