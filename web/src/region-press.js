r.onkeydown=r.onpointerdown=async e=>{if(!e.isTrusted||e.key!='Enter'&&e.button!=0||navigator.connection?.saveData)return;
try{const a=e.target.closest('a');if(a?.origin!==location.origin)return;const name=regionTarget(a.href);if(name)await fetch(regionPaths[name])}catch{}};
