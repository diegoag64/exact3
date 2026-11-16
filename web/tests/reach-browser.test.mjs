import {beforeAll,afterAll,test,expect} from 'bun:test';
import {mkdtempSync,readFileSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
const root=resolve(import.meta.dir,'../..');let browser,server,temp,data,cases,html,requests=[],waiting=[];
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
function replaceOnce(s,a,b){if(s.split(a).length!==2)throw Error('seed anchor must match once: '+a);return s.replace(a,b)}
beforeAll(async()=>{
  temp=mkdtempSync(resolve(tmpdir(),'exact-reach-'));
  const p=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','events','reach::'],{cwd:root,env:{...process.env,EXACT_REACH_CASES:resolve(temp,'cases.json'),EXACT_REACH_JOURNEY:resolve(temp,'journey.json')},stdout:'inherit',stderr:'inherit'});
  expect(await p.exited).toBe(0);cases=JSON.parse(readFileSync(resolve(temp,'cases.json')));data=JSON.parse(readFileSync(resolve(temp,'journey.json')));
  server=Bun.serve({port:0,fetch(req){if(new URL(req.url).pathname==='/unused')return Response.json([]);if(new URL(req.url).pathname==='/rows'){requests.push(req.headers.get('accept'));return new Promise(done=>waiting.push(done));}return new Response(html,{headers:{'content-type':'text/html'}})}});
  browser=await cdpBrowser();
},120000);
afterAll(async()=>{await browser?.close();for(const done of waiting.splice(0))done(new Response('',{status:500}));server?.stop(true);if(temp)rmSync(temp,{recursive:true,force:true})});
async function page(run){const {targetId,sessionId}=await browser.page();const call=(m,p)=>browser.cdp.send(m,p,sessionId);
  const errors=[];const listener=m=>{if(m.sessionId===sessionId&&m.method==='Runtime.exceptionThrown')errors.push(m.params.exceptionDetails)};browser.cdp.listeners.push(listener);
  const evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value};
  try{await call('Runtime.enable');await call('Page.enable');await call('Page.navigate',{url:server.url.href});for(let i=0;i<200&&!await evaluate("!!document.querySelector('[data-testid=pages]')");i++)await sleep(10);return await run(evaluate,errors)}finally{browser.cdp.listeners.splice(browser.cdp.listeners.indexOf(listener),1);await browser.cdp.send('Target.closeTarget',{targetId})}}
const list="document.querySelector('[data-testid=pages]')",state="document.querySelector('[data-testid=state]').textContent";
const frame="new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>requestAnimationFrame(done))))";
async function compare(mutate=s=>s,anchoring=false){
  requests=[];waiting=[];html=mutate(replaceOnce(data.html,'https://paging.example/rows',server.url.origin+'/rows'));
  return page(async(evaluate,errors)=>{
    const states=[await evaluate(state)];
    const poll=async predicate=>{for(let i=0;i<200&&!await predicate();i++)await sleep(10);expect(await predicate()).toBe(true)};
    for(const step of data.steps){
      if(step.offset!==undefined){await evaluate(`${list}.scrollTop=${step.offset};${list}.dispatchEvent(new Event('scroll'))`);await evaluate(frame)}
      else{await poll(async()=>waiting.length===1);const rows=Array.from({length:step.rows||0},(_,i)=>({id:String(i),title:'Row '+i,final:step.rows===60}));waiting.shift()(Response.json(rows,{status:step.status||200}));await poll(async()=>(await evaluate(state)).split('|')[1]!=='true');await evaluate(frame)}
      states.push(await evaluate(state));expect(states.at(-1)).toBe(data.states[states.length-1]);
    }
    expect(errors).toEqual([]);expect(states).toEqual(data.states);expect(requests.length).toBe(data.requests);expect(waiting.length).toBe(0);
    expect(requests.every(h=>h==='application/json')).toBe(true);
    expect(await evaluate(`${list}.children.length`)).toBe(60);
    if(anchoring){
      await evaluate(`${list}.scrollTop=400`);await evaluate(frame);
      const before=await evaluate(`({top:document.querySelector('[data-testid=row-10]').getBoundingClientRect().top,scroll:${list}.scrollTop})`);
      await evaluate(`${list}.firstElementChild.style.height='80px'`);await evaluate(frame);
      const after=await evaluate(`({top:document.querySelector('[data-testid=row-10]').getBoundingClientRect().top,scroll:${list}.scrollTop})`);
      expect(after.top).toBe(before.top);expect(after.scroll).toBe(before.scroll+40);
    }
    return states;
  });
}
test('served pages, failed page retry, last page and native anchoring agree with the runner',async()=>{
  await compare(s=>s,true);console.info('reach: 19 observations, 5 served requests including failure, unchanged success and re-entry; 60 retained rows; native scroll anchoring');
},30000);
test('served journey refuses duplicate, growth, margin, final-page and anchoring defects',async()=>{
  for(const [name,from,to]of [
    ['every scroll','if(within&&armed)','if(within)'],
    ['never rearms','if(!within)armed=true;',''],
    ['margin ignored','after=px(parts[1]||parts[0])','after=0'],
    ['failed page never rearms','if(!within)armed=true;','if(!within&&false)armed=true;'],
    ['repeats without leaving the band','if(!within)armed=true;','armed=true;'],
    ['requests after last','((resources[0].value.length<60)?(!resources[0].pending):(resources[0].value.length<60))','(!resources[0].pending)'],
    ['anchoring disabled','function listEdge(n,row){','function listEdge(n,row){n.style.overflowAnchor="none";'],
  ]){await expect(compare(s=>replaceOnce(s,from,to),name==='anchoring disabled'),name).rejects.toThrow();console.info('reach browser seed refused: '+name)}
},60000);
test('arithmetic matches the runner boundary; observer includes the zero-area boundary',async()=>{
  const observer=readFileSync(resolve(root,'web/tests/reach-observer.js'),'utf8');
  for(const row of cases)for(const mechanism of ['arithmetic','observer']){
    html=replaceOnce(row.html,'https://paging.example/unused',server.url.origin+'/unused');
    if(mechanism==='observer'){
      const start=html.indexOf('function listEdge('),end=html.indexOf('function attachEvent(',start);
      expect(start).toBeGreaterThan(0);expect(end).toBeGreaterThan(start);
      html=replaceOnce(html,html.slice(start,end),observer);
    }
    const seen=await page(async evaluate=>{
      await evaluate(frame);const values=[];
      for(const offset of [1000,row.boundary,row.boundary+1]){
        await evaluate(`${list}.scrollTop=${offset};${list}.dispatchEvent(new Event('scroll'))`);await evaluate(frame);
        values.push(Number(await evaluate("document.querySelector('[data-testid=ends]').textContent")));
      }
      return values;
    });
    expect(seen).toEqual(mechanism==='arithmetic'?[0,0,1]:[0,1,1]);
    if(mechanism==='arithmetic')await page(async evaluate=>{
      const values=[];
      const scroll=async offset=>{await evaluate(`${list}.scrollTop=${offset};${list}.dispatchEvent(new Event('scroll'))`);await evaluate(frame);values.push(Number(await evaluate("document.querySelector('[data-testid=ends]').textContent")))};
      for(const offset of [1000,row.boundary,row.boundary+1,row.boundary+2])await scroll(offset);
      await evaluate("document.querySelector('[data-testid=grow]').click()");await evaluate(frame);
      for(const offset of [row.boundary+2,row.boundary+641,row.boundary+642,row.boundary+700])await scroll(offset);
      await evaluate("document.querySelector('[data-testid=grow-one]').click()");await evaluate(frame);
      for(const offset of [row.boundary+700,row.boundary+701,1000,row.boundary+700])await scroll(offset);
      expect(values).toEqual(row.counts);
    });
    console.info(`reach boundary ${mechanism} ${row.margin}: ${JSON.stringify(seen)}`);
  }
},30000);
test('two thousand rows read as browser containment and as an estimated window',async()=>{
  const {brotliCompressSync,constants}=await import('node:zlib');
  const readings=[];
  for(const mode of ['content-visibility','window']){
    let product=replaceOnce(cases[0].html,'let s0=200;','let s0=2000;');
    if(mode==='window')product=replaceOnce(product,'function patch(parent,rows){',`function patch(parent,rows){if(parent.dataset.testid==='pages'){parent._allRows=rows;if(!parent._window){parent._window=true;parent.addEventListener('scroll',()=>patch(parent,parent._allRows),{passive:true});}const first=Math.max(0,Math.floor(parent.scrollTop/32)-10),last=Math.min(rows.length,first+40),spacer=(key,height)=>({tag:'div',key,attrs:{style:'height:'+height+'px;flex-shrink:0;'},children:[]});rows=[spacer('before',first*32),...rows.slice(first,last),spacer('after',(rows.length-last)*32)];}`);
    html=replaceOnce(product,'https://paging.example/unused',server.url.origin+'/unused')+`<script>let tasks=0;new PerformanceObserver(entries=>tasks+=entries.getEntries().length).observe({type:'longtask',buffered:true});const n=document.querySelector('[data-testid=pages]');requestAnimationFrame(()=>globalThis.firstContent=performance.now());</script>`;
    const raw=Buffer.byteLength(product),brotli=brotliCompressSync(Buffer.from(product),{params:{[constants.BROTLI_PARAM_QUALITY]:11,[constants.BROTLI_PARAM_LGWIN]:22}}).length;
    const reading=await page(async evaluate=>{
      await evaluate(frame);const firstContent=await evaluate('firstContent');
      await evaluate("new Promise(done=>{let i=0;function next(){n.scrollTop=(i++%30)*1800;if(i<30)requestAnimationFrame(next);else requestAnimationFrame(done)}requestAnimationFrame(next)})");
      await evaluate('n.scrollTop=0');await evaluate(frame);
      const count=await evaluate("n.querySelectorAll('[id^=row-]').length");
      expect(count).toBeGreaterThanOrEqual(mode==='window'?30:2000);expect(count).toBeLessThanOrEqual(mode==='window'?40:2000);
      const find=await evaluate("window.find('1999')");
      await evaluate("n.scrollTop=0;location.hash='row-1999'");await evaluate(frame);
      return {first_content_ms:firstContent,long_tasks:await evaluate('tasks'),rows:count,find,anchor:await evaluate('n.scrollTop>60000')};
    });
    expect(reading.find).toBe(mode==='content-visibility');expect(reading.anchor).toBe(mode==='content-visibility');
    readings.push({mode,raw,brotli,...reading});
  }
  console.info('REACH_2000='+JSON.stringify(readings));
},30000);

test('the absent estimate uses the runner default',async()=>{
  html=replaceOnce(cases[0].default_html,'https://paging.example/unused',server.url.origin+'/unused');
  await page(async evaluate=>{await evaluate(frame);expect(await evaluate(`getComputedStyle(${list}.firstElementChild).containIntrinsicSize`)).toBe('auto 32px')});
});
