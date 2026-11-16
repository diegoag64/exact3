// Native fetch and native event dispatch run the engine's recorded journey.
import {test,expect} from 'bun:test';
import {readFileSync,mkdtempSync,rmSync} from 'node:fs';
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
  const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test','sources-requests','requests_match_engine'],{cwd:root,env:{...process.env,EXACT_REQUESTS_ORIGIN:server.url.origin,EXACT_REQUESTS_RECORD:resolve(dir,'oracle.json')},stdout:'inherit',stderr:'inherit'});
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
