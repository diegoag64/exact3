import {beforeAll,afterAll,test,expect} from 'bun:test';
import {mkdtempSync,readFileSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser,suiteBrowser} from '../../tools/browser/launch.mjs';
const root=resolve(import.meta.dir,'../..');let browser,server,temp,data,cases,html,requests=[],waiting=[];
const webkit=process.env.EXACT_REACH_BROWSER==='webkit';
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
// Await the journey before entering the matcher so Bun keeps servicing Playwright's pipe.
const refusalMessage=pending=>pending.then(()=>undefined,error=>error.message);
function releaseReplies(){for(const done of waiting.splice(0))done(new Response('',{status:500}));}
function replaceOnce(s,a,b){if(s.split(a).length!==2)throw Error('seed anchor must match once: '+a);return s.replace(a,b)}
beforeAll(async()=>{
  temp=mkdtempSync(resolve(tmpdir(),'exact-reach-'));
  const p=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','events','reach::'],{cwd:root,env:{...process.env,EXACT_REACH_CASES:resolve(temp,'cases.json'),EXACT_REACH_JOURNEY:resolve(temp,'journey.json')},stdout:'inherit',stderr:'inherit'});
  expect(await p.exited).toBe(0);cases=JSON.parse(readFileSync(resolve(temp,'cases.json')));data=JSON.parse(readFileSync(resolve(temp,'journey.json')));
  server=Bun.serve({port:0,fetch(req){if(new URL(req.url).pathname==='/unused')return Response.json([]);if(new URL(req.url).pathname==='/rows'){requests.push(req.headers.get('accept'));return new Promise(done=>waiting.push(done));}return new Response(html,{headers:{'content-type':'text/html'}})}});
  browser=webkit?await suiteBrowser('webkit'):await cdpBrowser();
},120000);
afterAll(async()=>{releaseReplies();await browser?.close();server?.stop(true);if(temp)rmSync(temp,{recursive:true,force:true})});
async function page(run){
  if(webkit){
    const page=await browser.newPage();
    const errors=[];page.on('pageerror',error=>errors.push(error.message));
    try{
      await page.goto(server.url.href);
      await page.getByTestId('pages').waitFor({state:'attached'});
      return await run(expression=>page.evaluate(expression),errors);
    }finally{releaseReplies();await page.context().close();}
  }
  const {targetId,sessionId}=await browser.page();const call=(m,p)=>browser.cdp.send(m,p,sessionId);
  const errors=[];const listener=m=>{if(m.sessionId===sessionId&&m.method==='Runtime.exceptionThrown')errors.push(m.params.exceptionDetails)};browser.cdp.listeners.push(listener);
  const evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value};
  try{await call('Runtime.enable');await call('Page.enable');await call('Page.navigate',{url:server.url.href});for(let i=0;i<200&&!await evaluate("!!document.querySelector('[data-testid=pages]')");i++)await sleep(10);return await run(evaluate,errors)}finally{browser.cdp.listeners.splice(browser.cdp.listeners.indexOf(listener),1);await browser.cdp.send('Target.closeTarget',{targetId})}}
const list="document.querySelector('[data-testid=pages]')",state="document.querySelector('[data-testid=state]').textContent";
const frame="new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>requestAnimationFrame(done))))";
async function compare(mutate=s=>s,contained=false,journey=data){
  requests=[];waiting=[];html=replaceOnce(mutate(contained?data.contained_html:data.html),'https://paging.example/rows',server.url.origin+'/rows');
  return page(async(evaluate,errors)=>{
    const states=[await evaluate(state)];
    const poll=async predicate=>{for(let i=0;i<200&&!await predicate();i++)await sleep(10);expect(await predicate()).toBe(true)};
    for(const step of journey.steps){
      if(step.offset!==undefined){await evaluate(`${list}.scrollTop=${step.offset};${list}.dispatchEvent(new Event('scroll'))`);await evaluate(frame)}
      else{await poll(async()=>waiting.length===1);const rows=Array.from({length:step.rows||0},(_,i)=>({id:String(i),title:'Row '+i,final:step.rows===60}));waiting.shift()(Response.json(rows,{status:step.status||200}));await poll(async()=>(await evaluate(state)).split('|')[1]!=='true');await evaluate(frame)}
      states.push(await evaluate(state));expect(states.at(-1)).toBe(journey.states[states.length-1]);
    }
    expect(errors).toEqual([]);expect(states).toEqual(journey.states);expect(requests.length).toBe(journey.requests);expect(waiting.length).toBe(0);
    expect(requests.every(h=>h==='application/json')).toBe(true);
    const mounted=await evaluate(`Array.from(${list}.querySelectorAll('[data-testid^=row-]'),row=>row.dataset.testid)`);
    if(contained) expect(mounted).toHaveLength(60);
    else {
      const count=Number(states.at(-1).split('|',1)[0]);
      const tail='row-'+(count-1);
      expect(mounted).toContain(tail);
      expect(mounted.filter(id=>id!==tail).length,'ordinary band beside the margin edge').toBeLessThanOrEqual(9);
    }
    if(contained){
      const {before,after}=await evaluate(`(async()=>{
        const scroller=${list},first=scroller.firstElementChild;
        const row=scroller.querySelector('[data-testid=row-10]');
        const view=()=>({top:row.getBoundingClientRect().top,scroll:scroller.scrollTop});
        const landed=new Promise(done=>scroller.addEventListener('scroll',done,{once:true}));
        scroller.scrollTop=400;
        await landed;
        const before=view();
        const resized=new Promise(done=>{
          const observer=new ResizeObserver(()=>{
            if(first.getBoundingClientRect().height!==80)return;
            observer.disconnect();
            done();
          });
          observer.observe(first);
        });
        first.style.height='80px';
        await resized;
        return {before,after:view()};
      })()`);
      expect(before.scroll).toBe(400);
      expect(after.top,'native anchoring keeps the visible row in place').toBe(before.top);
      expect(after.scroll).toBe(before.scroll+40);
    }
    return states;
  });
}
test('contained pages, failed page retry, last page and native anchoring agree with the runner',async()=>{
  await compare(s=>s,true);
},30000);
const paging={
  steps:[{rows:20},{offset:460},{offset:461},{rows:40},{offset:1261},{rows:60},
    {offset:2061},{offset:2062},{offset:0},{offset:2061}],
  states:['0|true|false|0','20|false|false|0','20|false|false|0','20|true|false|1',
    '40|false|false|1','40|true|false|2','60|false|false|2','60|false|false|3',
    '60|false|false|3','60|false|false|3','60|false|false|3'],
  requests:3,
};
test('window paging mounts the margin edge and repeats only after data grows',async()=>{
  await compare(s=>s,false,paging);
  const seed=replaceOnce(data.html,'windowEdgePins(state,first,end,offset,height,pins);','');
  expect(await refusalMessage(compare(()=>seed,false,paging))).toContain('20|true|false|1');
},30000);
test('window paging keeps a failed page settled while the same edge leaves and returns',async()=>{
  await compare(s=>s,false,{
    steps:[{rows:20},{offset:461},{status:500},{offset:0},{offset:461}],
    states:['0|true|false|0','20|false|false|0','20|true|false|1','20|false|true|1',
      '20|false|true|1','20|false|true|1'],
    requests:2,
  });
},30000);
for(const [name,from,to,reason=/expect\(/]of [
    ['every scroll','if(within&&armed)','if(within)'],
    ['never rearms','if(!within)armed=true;',''],
    ['margin ignored','after=px(parts[1]||parts[0])','after=0'],
    ['failed page never rearms','if(!within)armed=true;','if(!within&&false)armed=true;'],
    ['repeats without leaving the band','if(!within)armed=true;','armed=true;'],
    ['requests after last','((resources[0].value.length<60)?(!resources[0].pending):(resources[0].value.length<60))','(!resources[0].pending)'],
    ['anchoring disabled','function listEdge(n,row){','function listEdge(n,row){n.style.overflowAnchor="none";',
      'native anchoring keeps the visible row in place'],
])test('served journey refuses '+name,async()=>{
  const seed=replaceOnce(data.contained_html,from,to);
  expect(await refusalMessage(compare(()=>seed,true))).toMatch(reason);
  console.info('reach browser seed refused: '+name);
},60000);
test('arithmetic matches the runner boundary; observer includes the zero-area boundary',async()=>{
  const observer=readFileSync(resolve(root,'web/tests/reach-observer.js'),'utf8');
  for(const row of cases)for(const mechanism of ['arithmetic','observer']){
    html=replaceOnce(mechanism==='observer'?row.contained_html:row.html,'https://paging.example/unused',server.url.origin+'/unused');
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
      // The runner rearms on exit. A window keeps the same accepted edge disarmed.
      expect(values).toEqual([...row.counts.slice(0,-1),row.counts.at(-2)]);
    });
    console.info(`reach boundary ${mechanism} ${row.margin}: ${JSON.stringify(seen)}`);
  }
},30000);
test('two thousand rows read as browser containment and as a proven window',async()=>{
  const {brotliCompressSync,constants}=await import('node:zlib');
  const readings=[];
  for(const mode of ['content-visibility','window']){
    const product=replaceOnce(mode==='window'?cases[0].html:cases[0].contained_html,'let s0=200;','let s0=2000;');
    html=replaceOnce(product,'https://paging.example/unused',server.url.origin+'/unused')+`<script>let tasks=null;if(PerformanceObserver.supportedEntryTypes.includes('longtask')){tasks=0;new PerformanceObserver(entries=>tasks+=entries.getEntries().length).observe({type:'longtask',buffered:true});}const n=document.querySelector('[data-testid=pages]');requestAnimationFrame(()=>globalThis.firstContent=performance.now());</script>`;
    const raw=Buffer.byteLength(product),brotli=brotliCompressSync(Buffer.from(product),{params:{[constants.BROTLI_PARAM_QUALITY]:11,[constants.BROTLI_PARAM_LGWIN]:22}}).length;
    const reading=await page(async evaluate=>{
      await evaluate(frame);const firstContent=await evaluate('firstContent');
      await evaluate("new Promise(done=>{let i=0;function next(){n.scrollTop=(i++%30)*1800;if(i<30)requestAnimationFrame(next);else requestAnimationFrame(done)}requestAnimationFrame(next)})");
      await evaluate('n.scrollTop=0');await evaluate(frame);
      const count=await evaluate("n.querySelectorAll('[id^=row-]').length");
      expect(count).toBeGreaterThanOrEqual(mode==='window'?10:2000);expect(count).toBeLessThanOrEqual(mode==='window'?14:2000);
      const find=await evaluate("window.find('1999')");
      await evaluate("n.scrollTop=0;location.hash='row-1999'");await evaluate(frame);
      return {first_content_ms:firstContent,long_tasks:await evaluate('tasks'),rows:count,find,anchor:await evaluate('n.scrollTop>60000')};
    });
    expect(reading.find).toBe(mode==='content-visibility');expect(reading.anchor).toBe(true);
    readings.push({mode,raw,brotli,...reading});
  }
  console.info('REACH_2000='+JSON.stringify(readings));
},30000);

test('the absent estimate uses the runner default',async()=>{
  html=replaceOnce(cases[0].default_html,'https://paging.example/unused',server.url.origin+'/unused');
  await page(async evaluate=>{await evaluate(frame);expect(await evaluate(`getComputedStyle(${list}.firstElementChild).containIntrinsicSize`)).toBe('auto 32px')});
});

async function readMarginBand(size,mutate=source=>source){
  const product=replaceOnce(cases[1].html,'let s0=200;','let s0='+size+';');
  html=replaceOnce(mutate(product),'https://paging.example/unused',server.url.origin+'/unused');
  const start=performance.now();
  return page(async evaluate=>{
    await evaluate(frame);
    const offset=(size-1)*32-640+1;
    await evaluate(`${list}.scrollTop=${offset};${list}.dispatchEvent(new Event('scroll'))`);
    await evaluate(frame);
    const rows=await evaluate(`Array.from(${list}.querySelectorAll('[id^=row-]'),row=>Number(row.id.slice(4)))`);
    expect(rows).toContain(size-1);
    expect(await evaluate("document.querySelector('[data-testid=ends]').textContent")).toBe('1');
    expect(rows.length,'an authored margin keeps a bounded band with one boundary row').toBeLessThanOrEqual(15);
    console.log(JSON.stringify({marginRows:size,mounted:rows.length,ms:performance.now()-start}));
  });
}

test('reach margins mount a bounded band at two list sizes',async()=>{
  for(const size of [200,2000])await readMarginBand(size);
  const seed=source=>replaceOnce(source,'pins.push(last);',
    'for(let row=0;row<next.length;row++)if(row<first||row>=end)pins.push(row);');
  expect(await refusalMessage(readMarginBand(200,seed))).toContain('an authored margin keeps a bounded band');
});
