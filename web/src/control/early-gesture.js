const freeze=e=>{
  const fields=e._fields=new Map();
  for(const n of r.querySelectorAll('[data-gesture-slot]')){
    const value=n.type==='checkbox'?n.checked:n.type==='range'?n.valueAsNumber:n.value;
    fields.set(Number(n.dataset.gestureSlot),value);
  }
  return e;
};
