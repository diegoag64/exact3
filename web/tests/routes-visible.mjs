// The scene supplies text and focusable controls; a plain multi-page document supplies native
// history. checkVisibility includes opacity and CSS visibility, but cannot detect occlusion,
// clipping, text colours matching the background, or text outside the viewport.
import {siteFor} from './routes-browser.mjs';
import {compareFrame} from './comparison.mjs';
export const painted=`[...new Set([...document.body.querySelectorAll('*')].filter(n=>!['SCRIPT','STYLE'].includes(n.tagName)&&n.checkVisibility({checkOpacity:true,checkVisibilityCSS:true,contentVisibilityAuto:true})).flatMap(n=>[...n.childNodes].filter(c=>c.nodeType===3).map(c=>c.textContent).filter(Boolean)))].sort()`;
const escape=s=>String(s).replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('"','&quot;');
const plain=f=>'<!doctype html><title>reference</title><body>'+f.plain.map(n=>n.press?`<button data-testid="${escape(n.id)}">${escape(n.text)}</button>`:n.input?`<input data-testid="${escape(n.id)}">`:`<div data-testid="${escape(n.id)}">${escape(n.text)}</div>`).join('');
const focus=page=>page.evaluate(`document.activeElement?.dataset.testid||document.activeElement?.tagName`);
export async function reference(tab,run){let frame;const page=await tab({cache:true});try{return await siteFor((_,res)=>{res.setHeader('Content-Type','text/html');res.end(plain(frame));},origin=>run({page,origin,set:f=>frame=f,focus:'BODY',departures:new Map()}));}finally{await page.close();}}
const notesPane = frame => frame.url.startsWith('/notes/') ? 'DIV' :
  frame.url==='/' ? 'list' : 'not-found';
const keepsFocus = (frame,id) => frame.plain.some(node => node.id===id && (node.press||node.input));
const pressed = (step,before) => {
  if(step.op==='press')return step.id;
  if(before.list&&['push','open'].includes(step.op))return null;
  if(step.op==='replace'&&step.url)return 'replaceTo';
  if(step.url||['save','increment','refresh','next','replace','refused'].includes(step.op))return step.op;
  return null;
};

// An entry captures the source control. A shared control keeps live focus.
// A Notes visit that covers its source lands on its own pane.
function expectedFocus(ref,step,before,after) {
  const delta=after.historyPosition-before.historyPosition;
  const changed=delta||after.url!==before.url||after.visit!==before.visit;
  if(step.op==='reload')return 'BODY';
  const trigger=pressed(step,before);
  const source=keepsFocus(before,trigger)?trigger:ref.focus;
  if(changed)ref.departures.set(before.historyPosition,source);
  if(delta<0||delta>0&&step.op==='forward'){
    const saved=ref.departures.get(after.historyPosition);
    return keepsFocus(after,saved)?saved:'BODY';
  }
  if(changed&&after.visits.length<before.visits.length)return 'BODY';
  if(keepsFocus(after,source))return source;
  if(after.list&&changed&&delta>=0)return notesPane(after);
  if(after.list&&!changed&&source===notesPane(after))return source;
  return 'BODY';
}
// Record every dimension at every checkpoint, including when another dimension already differs.
export async function observe(page,ref,p,i,errors){
  const want=p.expected[i],previous=p.expected[i-1],step=p.steps[i-1];ref.set(want);
  if(!i)await ref.page.navigate(ref.origin+want.url);
  else {
    const h=await ref.page.call('Page.getNavigationHistory'),delta=want.historyPosition-previous.historyPosition;
    ref.focus=expectedFocus(ref,step,previous,want);
    if(step.op==='reload')await ref.page.reload();
    else if(['back','forward'].includes(step.op)||delta<0){
      const entry=h.entries[h.currentIndex+delta];
      if(delta&&entry)await ref.page.call('Page.navigateToHistoryEntry',{entryId:entry.id});
    } else if(want.url!==previous.url||delta||want.visit!==previous.visit){
      if(delta===0)await ref.page.evaluate(`location.replace(${JSON.stringify(ref.origin+want.url)})`);
      else await ref.page.navigate(ref.origin+want.url,true);
    }
  }
  await Bun.sleep(30);
  await ref.page.evaluate(`navigation.updateCurrentEntry({state:{visit:${want.visit}}})`);
  const checks={painted:[await page.evaluate(painted),want.painted]};
  const h=await page.call('Page.getNavigationHistory'),rh=await ref.page.call('Page.getNavigationHistory');
  checks.history=[{length:h.entries.length,index:h.currentIndex,url:new URL(h.entries[h.currentIndex].url).pathname+new URL(h.entries[h.currentIndex].url).search},{length:rh.entries.length,index:rh.currentIndex,url:new URL(rh.entries[rh.currentIndex].url).pathname+new URL(rh.entries[rh.currentIndex].url).search}];
  checks.focus=[await focus(page),ref.focus];
  for(const [kind,[actual,expected]]of Object.entries(checks))try{compareFrame(actual,expected,`${p.name} checkpoint ${i} ${kind}`,kind);}catch(error){errors.push({step:i,kind,actual,expected});}
}
// Independent load/reload/deep-link legs, generated from every published route and the missing URL.
export async function lifecycle(page,origin,ref,entries,errors,home,press){
  const facts=async p=>{const h=await p.call('Page.getNavigationHistory');return {length:h.entries.length,index:h.currentIndex,url:new URL(h.entries[h.currentIndex].url).pathname+new URL(h.entries[h.currentIndex].url).search,focus:await focus(p)}};
  const check=async (label,expectedFocus)=>{await Bun.sleep(60);const a=await facts(page),b=await facts(ref.page);if(expectedFocus)b.focus=expectedFocus;for(const kind of Object.keys(a))if(a[kind]!==b[kind])errors.push({label,kind,actual:a[kind],expected:b[kind]});};
  for(const entry of entries){
    const f=entry.frame;if(!f?.plain)continue;ref.set(f);
    await page.navigate(origin+'/__outside');await ref.page.navigate(ref.origin+'/__outside');
    await page.navigate(origin+entry.url);await ref.page.navigate(ref.origin+f.url);await check(entry.url+' cold');
    await page.reload();await ref.page.reload();await check(entry.url+' reload');
    for(const delta of [-1,1]){for(const p of [page,ref.page]){const h=await p.call('Page.getNavigationHistory');await p.call('Page.navigateToHistoryEntry',{entryId:h.entries[h.currentIndex+delta].id});}await check(entry.url+(delta<0?' Back':' Forward'));}
  }
  // A trusted press, reload, Back and Forward keep the native entry and departure control.
  const row=home?.plain.find(n=>n.press&&n.id.startsWith('row-')),destination=entries.find(e=>e.url===(row?'/notes/'+row.id.slice(4):'/items/a'));
  if(home&&destination){
    await page.call('Page.addScriptToEvaluateOnNewDocument',{source:`self.fetch=async url=>new Response(JSON.stringify(String(url).endsWith('/notes')?[{id:1,title:'One'},{id:2,title:'Two'}]:{id:1,title:'One'}))`});
    ref.set(home);await page.navigate(origin+'/');await ref.page.navigate(ref.origin+'/');await Bun.sleep(60);
    if(!row)await page.evaluate(`(()=>{const n=document.querySelector('[data-testid=destination]');n.value='/items/a';n.dispatchEvent(new InputEvent('input',{bubbles:true}));})()`);
    const id=row?.id??'push';await press(ref.page,'[data-testid='+id+']');await press(page,'[data-testid='+id+']');ref.set(destination.frame);await ref.page.navigate(ref.origin+destination.url);await check('press',row?notesPane(destination.frame):id);
    await page.reload();await ref.page.reload();await check('press reload');
    for(const delta of [-1,1]){for(const p of [page,ref.page]){const h=await p.call('Page.getNavigationHistory');await p.call('Page.navigateToHistoryEntry',{entryId:h.entries[h.currentIndex+delta].id});}await check(delta<0?'press reload Back':'press reload Forward');}
  }

}
