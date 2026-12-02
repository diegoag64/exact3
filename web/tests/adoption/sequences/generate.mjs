import {admissionCases} from './admission.mjs';
import {writeFileSync} from 'node:fs';
import {join} from 'node:path';

export const seed = 0x71a4c985;
let state = seed;
function draw(n) {
  state ^= state << 13;
  state ^= state >>> 17;
  state ^= state << 5;
  return (state >>> 0) % n;
}
const pick = choices => choices[draw(choices.length)];
const kinds = ['text','password','checkbox','select','range','label'];
const text = k => ['text','password'].includes(k);

function page() {
  const controls = Array.from({length:1+draw(4)}, () => [pick(kinds),draw(4)!==0]);
  const actions = [pick(['save','clear'])];
  const editor = controls.findIndex(([k])=>text(k));
  if (editor>=0 && draw(2)) actions.push('submit');
  else if (draw(2)) actions.push(actions[0]==='save'?'clear':'save');
  return {controls,actions,large:!draw(3)};
}
function act({controls,actions}) {
  const index = draw(controls.length), [kind,reader] = controls[index];
  if (draw(3)===0 || !reader && text(kind)) {
    const name=pick(actions);
    return [name==='submit'?pick(['enter','button']):name];
  }
  if (text(kind)) return [pick(['type','silent','composition']),index,pick(['z','y','x','a',''])];
  if (kind==='checkbox'||kind==='label') return ['check',index];
  return [kind==='range'?'key':pick(['pointer','key']),index,draw(3)];
}
const pages = Array.from({length:48},page);
const phases = ['native','loading','dom','timer1','timer2','bound','afterBound','show'];
function sequence(i) {
  const shape=draw(pages.length), p=pages[shape];
  const length=draw(9);
  const back=pick(['load','load','load','load','recreated','recreated','retained']);
  const acts=Array.from({length},()=>act(p)).flatMap(a=>a[0]==='composition'?[['start',a[1],a[2]],['end',a[1]]]:[a]);
  const count=acts.length;
  return {shape,mode:pick(['release','development']),back,acts,arrive:draw(count+1),
    image:!!draw(2),tail:!!draw(2),restore:pick(phases),
    // A gesture may fall at either side of the parse wake or the grace period.
    wake:pick(['parsed','timer1','timer2','bound','show']),split:draw(count+1),
    engine:i<3000?'chromium':'firefox'};
}
const rows=Array.from({length:4000},(_,i)=>sequence(i));
// Keep drawing until the two native traversal windows each have a one-press
// witness on a page that reads both field types. Timing and acts use separate draws.
for(const after of [false,true]) {
  for(;;){
    const row=sequence(0), p=pages[row.shape];
    if(p.large && p.controls.some(([k,r])=>k==='text'&&r) &&
      p.controls.some(([k,r])=>k==='checkbox'&&r) && row.back==='recreated' &&
      row.restore==='native' && row.image && row.tail && row.acts.length===1 &&
      row.acts[0][0]==='save' && row.arrive===Number(!after) &&
      (!after||row.wake==='bound'&&row.split===0)){rows.push(row);break;}
  }
}
// A small page catalogue repeats across thousands of schedules. Complete its
// coverage of reader presence, drawing the missing shapes from the same stream.
for(const k of kinds)for(const reader of [false,true]){
  if(pages.some(p=>p.controls.some(([kind,r])=>kind===k&&reader===r)))continue;
  let p;
  do{p=page();}while(!p.controls.some(([kind,r])=>kind===k&&reader===r));
  const index=pages.push(p)-1;
  for(const engine of ['chromium','firefox'])for(const mode of ['release','development']){
    let r;
    do{r=sequence(engine==='chromium'?0:3000);}while(r.shape!==index||r.mode!==mode);
    rows.push(r);
  }
}
// A cached entry can also receive gestures after returning to its existing controls.
for(const engine of ['chromium','firefox'])for(const mode of ['release','development']){
  let count=0;
  while(count<20){
    const row=sequence(engine==='chromium'?0:3000), resume=draw(row.acts.length+1);
    if(row.mode!==mode||row.back!=='retained'||resume<Math.max(row.arrive,row.split)||
       resume!==row.acts.length-1||!['save','clear','enter','button'].includes(row.acts[resume][0]))continue;
    if(engine==='firefox'&&row.acts[resume][0]==='enter')continue;
    rows.push({...row,resume});
    count++;
  }
}
// An untouched recreated entry has no edits on either side of the traversal.
for(const engine of ['chromium','firefox'])for(const mode of ['release','development']){
  for(let shape=0;shape<pages.length;shape++){
    const schedule=sequence(engine==='chromium'?0:3000);
    rows.push({...schedule,engine,mode,shape,back:'recreated',restore:'native',acts:[],
      arrive:0,split:0,quietDeparture:true});
  }
}
// A text field read only by `change` keeps its page outside admission. Twelve more pages,
// one for every four of the catalogue's 48, are plain in every other respect: each control
// has a reader and no action clears a field. Their read text fields are read only by
// `change`, the first always and a later one on a draw, so some keep a field read at input
// beside it. Each has one schedule and one untouched recreated entry an engine and mode.
for(let count=0;count<12;){
  const p=page();
  if(p.controls.some(([,r])=>!r)||!p.controls.some(([k])=>text(k))||p.actions.includes('clear'))continue;
  let first=true;
  p.controls=p.controls.map(([k,r])=>{
    if(!text(k))return [k,r];
    const change=first||!draw(2);
    first=false;
    return [k,change?'change':r];
  });
  const index=pages.push({...p,classification:'change-only-text',awaited:true})-1;
  count++;
  for(const engine of ['chromium','firefox'])for(const mode of ['release','development']){
    let r;
    do{r=sequence(engine==='chromium'?0:3000);}while(r.shape!==index||r.mode!==mode);
    rows.push(r,{...sequence(engine==='chromium'?0:3000),engine,mode,shape:index,back:'recreated',restore:'native',acts:[],
      arrive:0,split:0,quietDeparture:true});
  }
}
for(const draw of admissionCases()){
  let index=pages.findIndex(p=>p.admission===draw.r.shape);
  if(index<0)index=pages.push({...draw.shape,admission:draw.r.shape,classification:draw.classification,awaited:draw.awaited})-1;
  rows.push({...draw.r,shape:index,admission:draw.id});
}
const dir=import.meta.dir;
writeFileSync(join(dir,'pages.json'),JSON.stringify(pages,null,2)+'\n');
for(let i=0;i<rows.length;i+=1000)writeFileSync(join(dir,'draws-'+i/1000+'.jsonl'),rows.slice(i,i+1000).map(r=>JSON.stringify(r)).join('\n')+'\n');
