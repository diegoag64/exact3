// Full publications own the base coordinates. Edits carry one literal displacement.
const hostShifts=[];
function hostValidShift(shift){
  return shift&&(shift.file==='app.contract'||shift.file==='app.forma')
    &&[shift.start,shift.end,shift.line,shift.column,shift.delta].every(Number.isSafeInteger)
    &&shift.start>=0&&shift.end>=shift.start&&shift.end+shift.delta>=shift.start
    &&shift.line>=1&&shift.column>=1&&shift.column+shift.delta>=1;
}
function hostAddShift(shift){
  if(!shift.delta)return;
  const last=hostShifts[hostShifts.length-1];
  if(last&&last.file===shift.file&&last.start===shift.start&&last.end+last.delta===shift.end){
    last.delta+=shift.delta;
    if(!last.delta)hostShifts.pop();
  }else hostShifts.push({...shift});
}
function hostMovePlace(place,boundary,delta){
  if(place.start>=boundary)place.start+=delta;
  place.end+=delta;
}
function hostUnshiftPlace(place){
  const next={...place};
  for(let i=hostShifts.length-1;i>=0;i--){
    const {file,end,delta}=hostShifts[i],boundary=end+delta;
    if(file===next.file&&next.end>=boundary)hostMovePlace(next,boundary,-delta);
  }
  return next;
}
function hostShiftRange(range,file=range.file){
  let next=range;
  for(const {file:source,end,line,column,delta}of hostShifts){
    if(source!==file||next.end<end)continue;
    if(next===range)next={...range};
    hostMovePlace(next,end,delta);
    if(next.line===line&&next.col>=column)next.col+=delta;
    if(next.end_line===line&&next.end_col>=column)next.end_col+=delta;
  }
  return next;
}
function hostShiftTrace(value){
  if(!hostShifts.length||!value||typeof value!=='object')return value;
  if(Array.isArray(value))return value.map(hostShiftTrace);
  if(typeof value.file==='string'&&Number.isSafeInteger(value.start)&&Number.isSafeInteger(value.end))return hostShiftRange(value);
  return Object.fromEntries(Object.entries(value).map(([key,part])=>[key,hostShiftTrace(part)]));
}
function hostButtonLayout(node,layout){
  if(layout===null)node.removeAttribute('data-exact-layout');
  else if(layout!==undefined&&node.getAttribute('data-exact-layout')!==layout)node.setAttribute('data-exact-layout',layout);
}
const hostBindEditStyle=hostBindStyle;
hostBindStyle=(node,site,suffix)=>{
  hostBindEditStyle(node,site,suffix);
  hostButtonLayout(node,hostSites[site]?.button_layout);
};
function hostDialSites(sites,styles){
  if(sites===undefined)return [];
  if(!Array.isArray(sites))throw Error('Invalid development dial sites; reopen the page');
  return sites.map(([site,property])=>{
    const record=hostSites[site],omitted=record?.origins.omitted?.[property]?.record;
    if(!omitted||!Object.hasOwn(styles,site))throw Error('Missing development dial reader; reopen the page');
    return {record,omitted,property};
  });
}
function hostAuthorColor({record,omitted,property}){
  const {bindings,tokens,omitted:omissions}=record.origins;
  bindings[property]={kind:'authored',range:omitted.applying};
  tokens[omitted.token]=[omitted.alias,omitted.declaration];
  record.site.tokens.push([property,omitted.token]);
  delete omissions[property];
}
const hostSetEdit=r.sessionHost.setTokens,hostReadInspect=r.sessionHost.inspect,hostReadTrace=r.sessionHost.styleTrace;
let hostEditReceipt;
function hostFinishEdit(edit,accepted){
  if(hostEditReceipt!==edit)return;
  if(accepted)hostEditReceipt=null;
  else location.reload();
}
r.sessionHost.finishEdit=hostFinishEdit;
r.sessionHost.setTokens=function(styles,sites,edit,css,dialSites){
  const replace=Array.isArray(sites);
  if(!replace&&!hostValidShift(sites))throw Error('Invalid development sites; reopen the page');
  const sheet=css===undefined?null:r.ownerDocument.head.querySelector('style[data-exact-edit-sheet]');
  if(css!==undefined&&(!sheet||typeof css!=='string'))throw Error('Invalid development stylesheet; reopen the page');
  const readers=hostDialSites(dialSites,styles);
  const layouts=new Map();
  if(replace)for(const site of Object.keys(styles)){
    const layout=sites[site]?.button_layout;
    if(layout!==hostSites[site]?.button_layout)layouts.set(site,layout);
  }
  const before=hostApplied;
  hostSetEdit.call(this,styles,replace?sites:hostSites);
  for(const reader of readers)hostAuthorColor(reader);
  if(sheet)sheet.textContent=css;
  if(layouts.size){
    const selector=Array.from(layouts.keys(),site=>'[data-site="'+site+'"]').join(',');
    for(const node of r.querySelectorAll(selector))hostButtonLayout(node,layouts.get(node.dataset.site));
  }
  if((sheet||layouts.size)&&hostApplied===before)hostAdvance();
  if(replace)hostShifts.length=0;else hostAddShift(sites);
  if(edit!==undefined){
    if(hostEditReceipt===undefined)addEventListener('pageshow',event=>{
      if(event.persisted&&hostEditReceipt!=null)self.exactSessionRestore(String(hostEditReceipt));
    });
    hostEditReceipt=edit;
  }
};
function hostInspectRange({file,site}){
  return {file,site:{...site,source:hostShiftRange(site.source,file)}};
}
r.sessionHost.inspect=function(id){
  return hostInspectRange(hostReadInspect.call(this,id));
};
r.sessionHost.styleTrace=function(id,property){
  return hostShiftTrace(hostReadTrace.call(this,id,property));
};
