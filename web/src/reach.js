function listEdge(n,row){if(n._edgeQueue){n._edgeQueue();return;}let pending,end,size,armed=true;
function check(){pending=false;if(!r.isConnected||!r.contains(n))return;const last=n.lastElementChild,len=n.children.length,port=n.clientHeight;if(!len||end&&n.contains(end)&&(end!==last||len>size))armed=true;end=last;size=len;if(!last||!port)return;const b=last.getBoundingClientRect(),parts=(n.getAttribute('data-exact-margin')||'100%').trim().split(/\s+/),px=s=>parseFloat(s)*(s.endsWith('%')?port/100:1),before=px(parts[0]),after=px(parts[1]||parts[0]),top=n.getBoundingClientRect().top+n.clientTop,within=b.top<top+port+after&&b.bottom>top-before;
if(!within)armed=true;
if(within&&armed){armed=false;if(n._eventRun({target:n,stopPropagation(){}})==='CommitRefused')armed=true;}}
n._edgeQueue=()=>{if(pending)return;pending=true;requestAnimationFrame(check);};n.addEventListener('scroll',n._edgeQueue,{passive:true});n._edgeQueue();}
