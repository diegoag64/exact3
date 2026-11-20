const warm=async e=>{if(!e.isTrusted||e.key!='Enter'&&e.button!=0||navigator.connection?.saveData)return;
try{const a=e.target.closest('a');if(a?.origin!==location.origin||a.closest('[hidden]')||!a.checkVisibility())return;const name=regionTarget(a.pathname);if(name&&!name[2]&&(await fetch(name[1])).ok)name[2]=1}catch{}};
const press=m=>{r[m]('keydown',warm);r[m]('pointerdown',warm)};press('addEventListener');
