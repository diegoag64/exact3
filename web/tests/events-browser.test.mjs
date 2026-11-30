import {afterAll,beforeAll,expect,test} from 'bun:test';
import {mkdtempSync,readFileSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
const root=resolve(import.meta.dir,'../..');
let browser,server,temp,data,html,requests=0,sourcePage=true;
function replaceOnce(source,from,to){
  if(source.split(from).length!==2)throw Error(`event seed needs exactly one ${JSON.stringify(from)} hook`);
  return source.replace(from,to);
}
beforeAll(async()=>{
  temp=mkdtempSync(resolve(tmpdir(),'exact-events-'));
  const out=resolve(temp,'cases.json');
  const p=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','events','events_browser_cases'],{cwd:root,env:{...process.env,EXACT_EVENTS_CASES:out},stdout:'inherit',stderr:'inherit'});
  expect(await p.exited).toBe(0);
  data=JSON.parse(readFileSync(out,'utf8'));
  expect(data.accepted_kinds).toBe(12);
  expect(data.awaited_kinds).toEqual(['navigate','submit']);
  server=Bun.serve({hostname:'127.0.0.1',port:0,fetch(req){
    if(new URL(req.url).pathname==='/rows'){requests++;return Response.json([]);}
    return new Response(sourcePage?(expect(html).toContain('https://events.example'),html.replaceAll('https://events.example',server.url.origin)):html,{headers:{'content-type':'text/html'}});
  }});
  browser=await cdpBrowser();
},120000);
afterAll(async()=>{await browser?.close();server?.stop(true);if(temp)rmSync(temp,{recursive:true,force:true});});
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
async function compare(mutate=s=>s,active=false,retire=false){
  sourcePage=!active;const expectedRequests=active?0:1;html=mutate(active?data.active_html:data.html);requests=0;
  const {targetId,sessionId}=await browser.page();
  const call=(m,p)=>browser.cdp.send(m,p,sessionId);
  const errors=[];
  const listener=m=>{if(m.sessionId===sessionId&&m.method==='Runtime.exceptionThrown')errors.push(m.params.exceptionDetails);};
  browser.cdp.listeners.push(listener);
  const evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
  const find=id=>`document.querySelector('[data-testid="${id}"]')`;
  const capture=()=>evaluate("document.querySelector('[data-testid=state]').textContent");
  const states=[];
  const keys=async(id,key,code)=>{await evaluate(`${find(id)}.focus()`);for(const type of ['keyDown','keyUp'])await call('Input.dispatchKeyEvent',{type,key,code,windowsVirtualKeyCode:key==='Enter'?13:key==='Escape'?27:9});};
  try{
    await call('Page.enable');await call('Runtime.enable');await call('Page.navigate',{url:server.url.href});
    for(let i=0;i<200&&!(requests===expectedRequests&&await evaluate("!!document.querySelector('[data-testid=focus]')?._eventAttached"));i++)await sleep(10);
    expect(requests).toBe(expectedRequests);
    states.push(await capture());
    await evaluate(`${find('press')}.click()`);states.push(await capture());
    if(!active){await evaluate(`${find('input')}.focus()`);await call('Input.insertText',{text:'typed'});states.push(await capture());}
    await evaluate(`${find('focus')}.focus()`);states.push(await capture());
    await evaluate(`${find('blur')}.focus();${find('blur')}.blur()`);states.push(await capture());
    await keys('key','Enter','Enter');states.push(await capture());
    await keys('keyup','Escape','Escape');states.push(await capture());
    await keys('keycapture','Tab','Tab');states.push(await capture());
    await evaluate(`${find('change')}.focus()`);await call('Input.insertText',{text:'committed'});await evaluate(`${find('change')}.blur()`);states.push(await capture());
    await evaluate(`${find('focusin')}.focus()`);states.push(await capture());
    await evaluate(`${find('focusout')}.focus();${find('focusout')}.blur()`);states.push(await capture());
    if(!active){await evaluate(`new Promise(done=>requestAnimationFrame(()=>{const n=${find('scroll')};n.scrollLeft=30;n.scrollTop=80;for(let i=0;i<3;i++)n.dispatchEvent(new Event('scroll'));requestAnimationFrame(()=>requestAnimationFrame(done));}))`);states.push(await capture());}
    expect(errors).toEqual([]);
    expect(requests).toBe(expectedRequests);
    expect(states).toEqual(active?data.active_states:data.states);
    if(retire){const result=await evaluate(`new Promise(done=>{const state=${find('state')},before=state.textContent;${find('scroll')}.dispatchEvent(new Event('scroll'));document.body.remove();requestAnimationFrame(()=>done({before,after:state.textContent}));})`);expect(result.after).toBe(result.before);}
    return states.length;
  }finally{browser.cdp.listeners.splice(browser.cdp.listeners.indexOf(listener),1);await browser.cdp.send('Target.closeTarget',{targetId});}
}
test('page listeners and native frames match eleven runner inputs without injected timers',async()=>{
  expect(await compare()).toBe(12);
  console.info('events: 11 accepted kinds, 12 observations, one real source request, no exceptions');
},30000);
test('comparison refuses duplicate frame delivery and a wrong carried key',async()=>{
  const seeds=[
    ['scroll more than once per frame','if(pending)return;',''],
    ['beforeinput cancels typing','n.onbeforeinput=()=>{n._ending=false;};','n.onbeforeinput=()=>n._ending=false;'],
    ['wrong carried value','const p0=e.key;write(4,finite(p0,"keyName"));','const p0="wrong";write(4,finite(p0,"keyName"));'],
  ];
  for(const [name,from,to]of seeds){
    await expect(compare(s=>replaceOnce(s,from,to)),name).rejects.toThrow();
    console.info('events seed refused: '+name);
  }
},60000);
test('seed hooks refuse absent and duplicate anchors',()=>{
  expect(()=>replaceOnce('absent','hook','attached')).toThrow();
  expect(()=>replaceOnce('hook hook','hook','attached')).toThrow();
});

test('scalar activation listeners match the runner and reject a wrong key',async()=>{
  expect(await compare(s=>s,true)).toBe(10);
  const from='value:raw.key},stopPropagation:()=>raw.stopPropagation()};e.stopPropagation();s4=';
  await expect(compare(s=>replaceOnce(s,from,from.replace('raw.key','"wrong"')),true)).rejects.toThrow();
  console.info('events active: 9 inputs, 10 observations, zero requests; wrong key refused');
},30000);

test('queued frame drops after its mount is detached',async()=>{
  expect(await compare(s=>s,false,true)).toBe(12);
  await expect(compare(s=>replaceOnce(s,'r.isConnected&&',''),false,true)).rejects.toThrow();
  console.info('events seed refused: detached mount delivers a queued frame');
},30000);
