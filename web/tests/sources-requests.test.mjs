// Native fetch and native event dispatch run the engine's recorded journey.
import {test,expect} from 'bun:test';
import {readFileSync,mkdtempSync,rmSync,existsSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {chromium} from 'playwright-core';
const root=resolve(import.meta.dir,'../..');
async function until(read,want){for(let i=0;i<100;i++){if(await read()===want)return;await Bun.sleep(10)}expect(await read()).toBe(want)}
import {seeds,seed} from './sources-seeds.mjs';

test('requests match the engine over native fetch and refuse every retained seed',async()=>{
  const dir=mkdtempSync(resolve(tmpdir(),'exact-requests-'));
  let html,requests=[],pending=[],browser;
  const server=Bun.serve({port:0,async fetch(req){
    const path=new URL(req.url).pathname;
    if(path.startsWith('/read/')||path.startsWith('/write/')){
      requests.push({method:req.method,url:req.url,path,headers:Object.fromEntries(['accept','content-type','x-client','x-schema'].filter(n=>req.headers.has(n)).map(n=>[n,req.headers.get(n)])),body:await req.text()});
      return new Promise(resolve=>pending.push(resolve));
    }
    return new Response(html,{headers:{'content-type':'text/html'}});
  }});
  try {
  const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test','sources-requests','requests_match_engine','--','--include-ignored'],{cwd:root,env:{...process.env,EXACT_REQUESTS_ORIGIN:server.url.origin,EXACT_REQUESTS_RECORD:resolve(dir,'oracle.json')},stdout:'inherit',stderr:'inherit'});
  expect(run.exitCode).toBe(0);
  const data=JSON.parse(readFileSync(resolve(dir,'oracle.json'),'utf8'));
  browser=await chromium.launch({executablePath:process.platform==='darwin'?'/Applications/Google Chrome.app/Contents/MacOS/Google Chrome':undefined,headless:true});
  async function compare(document,label){
    console.info("native journey: "+label);
    html=document;requests=[];pending=[];const page=await browser.newPage(),errors=[];page.on('pageerror',e=>errors.push(e.message));
    page.setDefaultTimeout(3000);const frames=[];
    async function capture(index){const expected=data.engine.frames[index];
      await until(()=>page.locator('[data-testid=reading]').textContent(),expected.reading);
      // Let the native reply's microtasks and DOM publication finish.
      await page.waitForTimeout(15);
      frames.push(await page.locator('[data-testid]').evaluateAll(nodes=>Object.fromEntries(nodes.filter(n=>['draft','answer','reading','busy','broken','failure','saved'].includes(n.dataset.testid)).map(n=>[n.dataset.testid,n.textContent]))));
    }
    try{
      await page.goto(server.url.href,{waitUntil:'domcontentloaded'});await capture(0);
      for(const [i,step]of data.engine.steps.entries()){
        if(step.press)await page.locator(`[data-testid=${step.press}]`).click({noWaitAfter:true});
        else{await until(()=>pending.length,1);pending.shift()(Response.json({data:{answer:{title:step.reply}}},{status:step.status??200}));}
        await capture(i+1);
      }
      await until(()=>requests.length,7);
      expect(errors).toEqual([]);return JSON.stringify({requests,frames});
    }finally{for(const resolve of pending.splice(0))resolve(new Response('{}'));await page.close();}
  }
    const baseline=await compare(data.html,'baseline');
    const canonical=v=>JSON.stringify(v,(_,x)=>x&&typeof x==='object'&&!Array.isArray(x)?Object.fromEntries(Object.entries(x).sort(([a],[b])=>a.localeCompare(b))):x);
    const wanted=canonical({requests:data.engine.requests,frames:data.engine.frames});
    expect(canonical(JSON.parse(baseline))).toBe(wanted);
    for(const [name,from,to]of seeds){const seen=await compare(seed(data.html,from,to),name);expect(canonical(JSON.parse(seen)),name).not.toBe(wanted);console.info('request seed refused: '+name);}
    for(const [,from,to]of seeds)expect(()=>seed(data.html.replaceAll(from,''),from,to)).toThrow('exactly once');
    console.info('requests: 7 native requests, 11 text frames, 8 behavioral seeds, no injected transport');
  }finally{server.stop(true);await browser?.close();rmSync(dir,{recursive:true,force:true});}
},180000);

// The fixture declares Int for the small whole alpha cases, Float otherwise.
// JSON.parse alone accepts 24.0 for either; an Int transport must reject that token.
function acceptsValueBody(body, integer) {
  try {
    const v=JSON.parse(body), p=v.payload;
    const token=body.match(/"alpha":([^,}]+)/)?.[1];
    return typeof v.alpha==='number' && Number.isFinite(v.alpha)
      && (!integer || /^-?(0|[1-9][0-9]*)$/.test(token))
      && (v.after===null || typeof v.after==='string') && typeof v.zeta==='string'
      && typeof p.zeta==='string' && p.absent===null && typeof p.present==='string'
      && Array.isArray(p.values) && p.values.every(n=>typeof n==='number'&&Number.isFinite(n));
  } catch { return false; }
}

test('numeric request bytes match the runner through a typed local server',async()=>{
  const dir=mkdtempSync(resolve(tmpdir(),'exact-request-values-'));
  let html, row, seen=[], browser;
  const server=Bun.serve({port:0,async fetch(req){
    if(new URL(req.url).pathname.startsWith('/read/')) {
      const body=await req.text(),integer=['24','-24','0'].includes(row.number);
      const accepted=acceptsValueBody(body,integer);
      seen.push({body,accepted,url:req.url,header:req.headers.get('x-schema')});
      return Response.json(accepted?{data:{answer:{title:'accepted'}}}:{errors:[{message:'invalid variable type'}]},{status:accepted?200:422});
    }
    return new Response(html,{headers:{'content-type':'text/html'}});
  }});
  try {
    const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test','sources-requests','requests_numeric_wire_matches_runner','--','--include-ignored'],{cwd:root,env:{...process.env,EXACT_REQUESTS_ORIGIN:server.url.origin,EXACT_REQUEST_VALUES_RECORD:resolve(dir,'values.json')},stdout:'pipe',stderr:'pipe'});
    expect(existsSync(resolve(dir,'values.json')),new TextDecoder().decode(run.stdout)+new TextDecoder().decode(run.stderr)).toBe(true);
    const cases=JSON.parse(readFileSync(resolve(dir,'values.json'),'utf8'));
    expect(cases).toHaveLength(12);
    browser=await chromium.launch({headless:true,executablePath:process.platform==='darwin'?'/Applications/Google Chrome.app/Contents/MacOS/Google Chrome':undefined});
    const failures=[];
    async function send(document) {
      html=document;seen=[];const page=await browser.newPage(),errors=[];
      page.on('pageerror',e=>errors.push(e.message));
      try {await page.goto(server.url.href);await until(()=>seen.length,1);await page.waitForTimeout(10);expect(errors).toEqual([]);
        return {...seen[0],numberWrites:await page.evaluate(()=>globalThis.numberWrites),surfaces:await page.evaluate(()=>{const input=document.querySelector('[data-testid=numeric-input]');return [document.querySelector('[data-testid=numeric-text]').textContent,input.value,input.getAttribute('aria-valuenow'),document.querySelector('[data-testid^="number-"]').dataset.testid]})};}
      finally {await page.close();}
    }
    for(row of cases) {
      const actual=await send(row.html);
      if(actual.body!==row.request.body || actual.body!==row.body || !actual.accepted)
        failures.push(`${row.literal}: accepted=${actual.accepted}; body=${actual.body}; expected=${row.body}`);
      expect(actual.header).toBe(row.number);
      expect(actual.surfaces).toEqual([row.number,row.number,row.number,'number-'+row.number]);
      expect(actual.url).toBe(row.request.url);
      if(row.history) {
        html=row.history;const page=await browser.newPage();
        try {await page.goto(server.url.href);expect(await page.locator('[data-testid=number]').textContent()).toBe(row.number);
          const state=await page.evaluate(()=>({state:navigation.currentEntry.getState(),stored:localStorage.length}));
          expect(state.state.visitState).toContain(Number(row.number));expect(state.stored).toBe(0);
        } finally {await page.close();}
      }
    }
    expect(failures,'raw bytes and declared variable types').toEqual([]);
    expect(run.exitCode,new TextDecoder().decode(run.stdout)+new TextDecoder().decode(run.stderr)).toBe(0);
    row=cases[0];
    const counted=seed(row.html,'function $jsonNumber(n){','function $jsonNumber(n){globalThis.numberWrites=(globalThis.numberWrites||0)+1;');
    const real=await send(counted);expect(real.numberWrites).toBe(3);expect(real.body).toBe(row.request.body);
    // Retained seed: restore float spelling in the emitted numeric encoder.
    const seeded=seed(row.html,'return String(n)',"return Number.isInteger(n)?n+'.0':String(n)");
    const bad=await send(seeded);
    expect(bad.body).not.toBe(row.request.body);expect(bad.accepted).toBe(false);
    expect(()=>seed(row.html.replaceAll('return String(n)',''),'return String(n)','return 0')).toThrow('exactly once');
    for(const body of [row.body.replace('"alpha":24','"alpha":"24"'),row.body.replace('[24,24.5]','["24",24.5]')])expect(acceptsValueBody(body,true)).toBe(false);
    console.info('request values: 12 raw Chrome/runner bodies; typed server rejects float-spelled Int and wrong scalar/list types');
  } finally {server.stop(true);await browser?.close();rmSync(dir,{recursive:true,force:true});}
},180000);
