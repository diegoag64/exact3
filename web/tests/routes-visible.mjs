// The scene supplies text and controls; a plain multi-page document supplies browser history
// and focus. checkVisibility includes opacity and CSS visibility, but cannot detect occlusion,
// clipping, text colours matching the background, or text outside the viewport.
import {siteFor} from './routes-browser.mjs';
import {compareFrame} from './comparison.mjs';
export const painted=`[...new Set([...document.body.querySelectorAll('*')].filter(n=>!['SCRIPT','STYLE'].includes(n.tagName)&&n.checkVisibility({checkOpacity:true,checkVisibilityCSS:true,contentVisibilityAuto:true})).flatMap(n=>[...n.childNodes].filter(c=>c.nodeType===3).map(c=>c.textContent).filter(Boolean)))].sort()`;
const escape=s=>String(s).replaceAll('&','&amp;').replaceAll('<','&lt;').replaceAll('"','&quot;');
const plain=f=>'<!doctype html><title>reference</title><body>'+f.plain.map(n=>n.press?`<button data-testid="${escape(n.id)}">${escape(n.text)}</button>`:n.input?`<input data-testid="${escape(n.id)}">`:`<div data-testid="${escape(n.id)}">${escape(n.text)}</div>`).join('');
const focus=page=>page.evaluate(`document.activeElement?.dataset.testid||document.activeElement?.tagName`);
export async function reference(tab,run){let frame;const page=await tab();try{return await siteFor((_,res)=>{res.setHeader('Content-Type','text/html');res.end(plain(frame));},origin=>run({page,origin,set:f=>frame=f}));}finally{await page.close();}}
// Record every dimension at every checkpoint, including when another dimension already differs.
export async function observe(page,ref,p,i,errors){
  const want=p.expected[i],previous=p.expected[i-1],step=p.steps[i-1];ref.set(want);
  if(!i)await ref.page.navigate(ref.origin+want.url);
  else {
    const h=await ref.page.call('Page.getNavigationHistory'),delta=want.historyPosition-previous.historyPosition;
    if(step.op==='reload')await ref.page.reload();
    else if(['back','forward'].includes(step.op)){
      const index=h.currentIndex+(step.op==='back'?-1:1);if(index>0&&h.entries[index])await ref.page.call('Page.navigateToHistoryEntry',{entryId:h.entries[index].id});
    } else if(want.url!==previous.url||delta||want.visit!==previous.visit){
      // Native departure retains the pressed control in the bfcache. Arrival uses body focus.
      const id=step.id??(p.expected[0].list&&step.op==='push'?'row-'+step.url.split('/').at(-1):step.url?(step.op==='replace'?'replaceTo':step.op):step.op);
      await ref.page.evaluate(`document.querySelector('[data-testid="'+${JSON.stringify(id)}+'"]')?.focus()`);
      const target=await ref.page.evaluate(`navigation.entries().findLast(e=>e.index!==navigation.currentEntry.index&&e.getState()?.visit===${want.visit}&&e.url===${JSON.stringify(ref.origin+want.url)})?.key`);
      if(target)await ref.page.evaluate(`navigation.traverseTo(${JSON.stringify(target)})&&undefined`);
      else if(delta>0&&h.entries[h.currentIndex+1]?.url===ref.origin+want.url)await ref.page.call('Page.navigateToHistoryEntry',{entryId:h.entries[h.currentIndex+1].id});
      else if(delta<=0)await ref.page.evaluate(`location.replace(${JSON.stringify(ref.origin+want.url)})`);
      else await ref.page.navigate(ref.origin+want.url);
    } else {
      // Resource replies change the reference's controls without navigating or changing focus.
      if(step.op==='press'||['save','increment','refresh','push','replace','go','open'].includes(step.op))await ref.page.evaluate(`document.querySelector('[data-testid="'+${JSON.stringify(step.id??(step.op==='replace'?'replaceTo':step.op))}+'"]')?.focus()`);
      const active=await focus(ref.page);await ref.page.evaluate(`document.body.innerHTML=${JSON.stringify(plain(want).split('<body>')[1])};document.querySelector('[data-testid="'+${JSON.stringify(active)}+'"]')?.focus()`);
    }
  }
  await Bun.sleep(30);
  await ref.page.evaluate(`navigation.updateCurrentEntry({state:{visit:${want.visit}}})`);
  const checks={painted:[await page.evaluate(painted),want.painted]};
  const h=await page.call('Page.getNavigationHistory'),rh=await ref.page.call('Page.getNavigationHistory');
  checks.history=[{length:h.entries.length,index:h.currentIndex,url:new URL(h.entries[h.currentIndex].url).pathname+new URL(h.entries[h.currentIndex].url).search},{length:rh.entries.length,index:rh.currentIndex,url:new URL(rh.entries[rh.currentIndex].url).pathname+new URL(rh.entries[rh.currentIndex].url).search}];
  checks.focus=[await focus(page),await focus(ref.page)];
  for(const [kind,[actual,expected]]of Object.entries(checks))try{compareFrame(actual,expected,`${p.name} checkpoint ${i} ${kind}`,kind);}catch(error){errors.push({step:i,kind,actual,expected});}
}
// Independent load/reload/deep-link legs, generated from every published route and the missing URL.
export async function lifecycle(page,origin,ref,entries,errors,home,press){
  const facts=async p=>{const h=await p.call('Page.getNavigationHistory');return {length:h.entries.length,index:h.currentIndex,url:new URL(h.entries[h.currentIndex].url).pathname+new URL(h.entries[h.currentIndex].url).search,focus:await focus(p)}};
  const check=async label=>{await Bun.sleep(60);const a=await facts(page),b=await facts(ref.page);for(const kind of Object.keys(a))if(a[kind]!==b[kind])errors.push({label,kind,actual:a[kind],expected:b[kind]});};
  for(const entry of entries){
    const f=entry.frame;if(!f?.plain)continue;ref.set(f);
    await page.navigate(origin+'/__outside');await ref.page.navigate(ref.origin+'/__outside');
    await page.navigate(origin+entry.url);await ref.page.navigate(ref.origin+f.url);await check(entry.url+' cold');
    await page.call('Page.reload');await ref.page.call('Page.reload');await check(entry.url+' reload');
    for(const delta of [-1,1]){for(const p of [page,ref.page]){const h=await p.call('Page.getNavigationHistory');await p.call('Page.navigateToHistoryEntry',{entryId:h.entries[h.currentIndex+delta].id});}await check(entry.url+(delta<0?' Back':' Forward'));}
  }
  // A trusted press, reload, Back and Forward keep the native entry and departure control.
  const row=home?.plain.find(n=>n.press&&n.id.startsWith('row-')),destination=entries.find(e=>e.url===(row?'/notes/'+row.id.slice(4):'/items/a'));
  if(home&&destination){
    await page.call('Page.addScriptToEvaluateOnNewDocument',{source:`self.fetch=async url=>new Response(JSON.stringify(String(url).endsWith('/notes')?[{id:1,title:'One'},{id:2,title:'Two'}]:{id:1,title:'One'}))`});
    ref.set(home);await page.navigate(origin+'/');await ref.page.navigate(ref.origin+'/');await Bun.sleep(60);
    if(!row)await page.evaluate(`(()=>{const n=document.querySelector('[data-testid=destination]');n.value='/items/a';n.dispatchEvent(new InputEvent('input',{bubbles:true}));})()`);
    const id=row?.id??'push';await press(ref.page,'[data-testid='+id+']');await press(page,'[data-testid='+id+']');ref.set(destination.frame);await ref.page.navigate(ref.origin+destination.url);await check('press');
    await page.call('Page.reload');await ref.page.call('Page.reload');await check('press reload');
    for(const delta of [-1,1]){for(const p of [page,ref.page]){const h=await p.call('Page.getNavigationHistory');await p.call('Page.navigateToHistoryEntry',{entryId:h.entries[h.currentIndex+delta].id});}await check(delta<0?'press reload Back':'press reload Forward');}
  }

}
