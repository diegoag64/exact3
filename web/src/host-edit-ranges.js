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
function hostShiftRange(range,file=range.file){
  let next=range;
  for(const {file:source,end,line,column,delta}of hostShifts){
    if(source!==file||next.end<end)continue;
    if(next===range)next={...range};
    if(next.start>=end)next.start+=delta;
    next.end+=delta;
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
const hostSetEdit=r.sessionHost.setTokens,hostReadInspect=r.sessionHost.inspect,hostReadTrace=r.sessionHost.styleTrace;
let hostEditReceipt;
function hostFinishEdit(edit,accepted){
  if(hostEditReceipt!==edit)return;
  if(accepted)hostEditReceipt=null;
  else location.reload();
}
r.sessionHost.finishEdit=hostFinishEdit;
r.sessionHost.setTokens=function(styles,sites,edit){
  const replace=Array.isArray(sites);
  if(!replace&&!hostValidShift(sites))throw Error('Invalid development sites; reopen the page');
  hostSetEdit.call(this,styles,replace?sites:hostSites);
  if(replace)hostShifts.length=0;else hostAddShift(sites);
  if(edit!==undefined){
    if(hostEditReceipt===undefined)addEventListener('pageshow',event=>{
      if(event.persisted&&hostEditReceipt!=null)self.exactSessionRestore(String(hostEditReceipt));
    });
    hostEditReceipt=edit;
  }
};
r.sessionHost.inspect=function(id){
  const {file,site}=hostReadInspect.call(this,id);
  return {file,site:{...site,source:hostShiftRange(site.source,file)}};
};
r.sessionHost.styleTrace=function(id,property){
  return hostShiftTrace(hostReadTrace.call(this,id,property));
};
