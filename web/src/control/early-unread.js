r.addEventListener('input',e=>{
  const n=e.target;
  if(!unread.has(n.dataset.k))return;
  if(n.type==='checkbox')n.checked=n.defaultChecked;
  else if(n.localName==='select')n.selectedIndex=Math.max(0,[...n.options].findIndex(o=>o.defaultSelected));
  else n.value=n.defaultValue;
},{capture:true,signal:(r._watch??=new AbortController()).signal});
