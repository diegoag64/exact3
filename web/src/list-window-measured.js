// The index holds measured deviations from the estimate.
function measuredWindowExtent(state,observer,widthTarget,signal,scrollTarget){
  const {rail,pitch,queue}=state;
  /*control.measure-count*/
  let rows=[],width,invalid=false;
  const tree=new Map(),heights=new Map(),pending=new Map(),dirty=new Set();
  state.markKeys=positions=>{for(const i of positions)dirty.add(i);};
  const reset=()=>{invalid=true;pending.clear();queue();};
  state.resize=entries=>{
    for(const entry of entries){
      if(entry.target===widthTarget){
        const next=entry.contentRect.width;
        if(width!==undefined&&width!==next)reset();
        width=next;
      }else if(entry.target.parentElement===rail){
        const key=entry.target.firstElementChild?.dataset.k;
        const height=entry.contentRect.height;
        if(key!==undefined&&(height>0||entry.target.getClientRects().length))pending.set(key,height);
      }
    }
    return !invalid&&pending.size>0;
  };
  const fonts=document.fonts;
  let ready;
  function settle(){
    const pending=fonts.ready;
    if(pending===ready)return;
    ready=pending;
    ready.then(()=>{if(!signal.aborted)reset();});
  }
  fonts.addEventListener('loading',settle,{signal});
  if(fonts.status==='loading')settle();
  function adjust(i,from,to){
    const delta=(to??pitch)-(from??pitch);
    if(!delta)return false;
    for(i++;i<=state.next.length;i+=i&-i){
      /*control.work-add*/
      tree.set(i,(tree.get(i)||0)+delta);
    }
    return true;
  }
  function deviationAt(i){
    let y=0;
    for(;i>0;i-=i&-i){
      /*control.work-sum*/
      y+=tree.get(i)||0;
    }
    return y;
  }
  state.offsetAt=i=>i*pitch+deviationAt(Math.min(i,rows.length));
  state.rowAt=y=>{
    let i=0;
    for(let step=2**Math.floor(Math.log2(rows.length||1));step>=1;step/=2){
      /*control.work-search*/
      const j=i+step,cost=(tree.get(j)||0)+step*pitch;
      if(j<=rows.length&&cost<=y){y-=cost;i=j;}
    }
    return i;
  };
  state.revise=next=>{
    let changed=invalid;
    if(invalid){
      invalid=false;
      heights.clear();
      tree.clear();
      for(const slot of state.slots.values()){observer.unobserve(slot);observer.observe(slot);}
    }
    const before=rows.length,after=next.length;
    for(let i=after+1;i<=before;i++)tree.delete(i);
    let inherited;
    for(let i=before+1;i<=after;i++){
      const left=i-(i&-i);
      if(left>=before)continue;
      inherited??=deviationAt(before);
      const value=inherited-deviationAt(left);
      if(value)tree.set(i,value);
    }
    for(const i of dirty){
      /*control.work-reindex*/
      const oldKey=rows[i]?.key,newKey=next[i]?.key;
      if(oldKey===newKey)continue;
      adjust(i,heights.get(oldKey),heights.get(newKey));
      if(!state.keys.has(oldKey))heights.delete(oldKey);
    }
    rows=next;
    dirty.clear();
    for(const [key,height] of pending){
      const i=state.keys.get(key);
      if(i===undefined)continue;
      /*control.work-measure*/
      changed=adjust(i,heights.get(key),height)||changed;
      heights.set(key,height);
    }
    pending.clear();
    return changed;
  };
  state.measured=key=>heights.has(key);
  state.observer=observer;
  const options={passive:true,signal};
  scrollTarget.addEventListener('scrollend',()=>{state.scrolling=false;queue();},options);
  scrollTarget.addEventListener('pointerdown',()=>{state.pressed=true;},options);
  for(const name of ['pointerup','pointercancel','dragend'])addEventListener(name,()=>{
    if(state.pressed){state.pressed=false;queue();}
  },options);
  state.publish=(total,force)=>{
    const before=state.total;
    if(!force&&total<before&&(state.scrolling||state.pressed))return;
    if(total!==before){
      state.total=total;
      rail.style.height=total+'px';
    }
  };
}
