// The index holds measured deviations from the estimate.
function measuredWindowExtent(state,observer,/*control.width-parameter*/signal,scrollTarget){
  const {rail,pitch,queue,port,node}=state;
  let rows=[],/*control.width-local*/invalid=false,anchor;
  /*control.height-table*/const tree=new Map(),/*control.heights*/pending=new Map(),dirty=new Set();/*control.height-reuse*//*control.fresh-heights*/
  state.markKeys=positions=>{/*control.retire-approach*/for(const i of positions)dirty.add(i);};
  const reset=()=>{invalid=true;pending.clear();/*control.reset-approach*/queue();};
  state.resize=entries=>{
    for(const entry of entries){
      if(entry.target===/*control.width-target*/){
        const next=entry.contentRect.width;
        /*control.width-observed*/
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
  state.revise=(next,key,d,actual)=>{
    const y=(anchor||invalid)&&port.scrollTop;
    if(anchor&&(anchor.k!==key||anchor.y!==y||!state.keys.has(key)))anchor=undefined;
    let changed=invalid;
    if(invalid){
      if(actual>=0&&y>0&&state.keys.has(key))anchor??={k:key,d,y};
      invalid=false;
      heights.clear();/*control.clear-fresh*/
      tree.clear();/*control.reset-rail*/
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
      if(!state.keys.has(oldKey))/*control.forget-height*/
    }
    /*control.indexed-rows*/rows=next;
    dirty.clear();
    for(const [key,height] of pending){
      const i=state.keys.get(key);
      if(i===undefined)continue;
      /*control.work-measure*/
      changed=adjust(i,heights.get(key),height)||changed;
      heights.set(key,height);/*control.record-fresh*/
    }
    pending.clear();
    return changed;
  };
  state.restore=(offset,d,placing)=>{
    /*control.work-anchor*/
    if(!anchor)return offset;
    const h=heights.get(anchor.k);
    // Delivery can place slots before the rail can accommodate the restored offset.
    const depth=placing?Math.min(anchor.d,d):anchor.d;
    if(h!==undefined&&!placing)anchor=undefined;
    return offset+Math.min(depth,Math.max(0,(h??pitch)-1))-d;
  };
  state.move=offset=>{
    /*control.work-correct*/
    /*control.travel-before*/
    /*control.scroll-owner*/
    // Use the accepted position because the browser can clamp or round the write.
    /*control.save-travel*/
  };
  state.measured=key=>/*control.measured-keys*/.has(key);
  /*control.approached*/state.observer=observer;
  const options={passive:true,signal};
  scrollTarget.addEventListener('scrollend',()=>{state.scrolling=false;queue();},options);
  scrollTarget.addEventListener('pointerdown',()=>{anchor=undefined;state.pressed=true;},options);
  /*control.focus-reset*/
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
