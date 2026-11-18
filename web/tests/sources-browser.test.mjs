// The source table's emitted page against the hostless engine, with retained mutations.
import { beforeAll, afterAll, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import {suiteBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';
const root=resolve(import.meta.dir,'../..');
let temp,data,browser,page,server,html,body,status;
beforeAll(async()=>{
  const target=resolve(root,'target');
  mkdirSync(target,{recursive:true});
  temp=mkdtempSync(resolve(target,'sources-browser-'));
  const cases=resolve(temp,'cases.json');
  const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test','sources','sources_table_matches_engine','--','--include-ignored'],{cwd:root,env:{...process.env,EXACT_SOURCES_CASES_OUT:cases},stdout:'inherit',stderr:'inherit'});
  if(run.exitCode)throw Error('source comparison failed');
  data=JSON.parse(readFileSync(cases,'utf8'));
  browser=await suiteBrowser();
  page=await browser.newPage();
  server=Bun.serve({port:0,fetch:req=>new URL(req.url).pathname==='/rows'?new Response(body,{status}):new Response(html.replaceAll('https://sources.example',server.url.origin),{headers:{'content-type':'text/html'}})});
},180000);
afterAll(async()=>{
  try{server?.stop(true);await browser?.close()}
  finally{if(temp)rmSync(temp,{recursive:true,force:true})}
});
async function show(document=data.html,rows=data.rows,code=200){
  html=document;body=rows;status=code;
  await page.goto(server.url.href);
  await fixtureReady(page, 'sources', `document.querySelector('[data-testid="failure"]')?.textContent!=='none'||!!document.querySelector('[data-testid="bool-0"]')`);
  const seen=await page.locator('[data-testid]').evaluateAll(nodes=>Object.fromEntries(nodes.map(n=>[n.dataset.testid,n.textContent])));
  for(const key in seen)seen[key]=seen[key].replaceAll(server.url.origin,'https://sources.example');
  return seen;
}
const diff=(want,seen)=>Object.keys(want).filter(k=>want[k]!==seen[k]);
test('every source row agrees in Chrome',async()=>{
  const seen=await show();expect(diff(data.engine,seen)).toEqual([]);
  const refusal=await show(data.html,'{"private":"hidden"}',403);
  expect(diff(data.refusal,refusal)).toEqual([]);
  if(process.env.EXACT_SOURCES_RECORD==='1')writeFileSync(resolve(root,'web/tests/sources-chrome.json'),JSON.stringify({engine:data.engine,refusal:data.refusal,html:data.html,chrome:browser.browser.version()},null,1)+'\n');
});
test('seeded source decoders are refused',async()=>{
  const seeds=[
    ["$scalar(v,'boolean')","String(v)",data.rows,data.engine],
    ["v==null?null:","v==null?'null':",data.rows,data.engine],
    ["$scalar(v,'number')","v",'[{"number":"wrong"}]',{'failure':'load: field `number`: expected a number, got a string'}],
    ["source+': HTTP '+reply.status+' from '+origin","JSON.parse(reply.body).private",'{"private":"hidden"}',data.refusal,403],
  ];
  for(const [from,to,rows,want,code=200]of seeds){expect(data.html).toContain(from);const seen=await show(data.html.replaceAll(from,to),rows,code);expect(diff(want,seen).length,from).toBeGreaterThan(0)}
});

test('a failed internal turn is spent once, with a seed that retries it',async()=>{
  const hook="scan(true);schedule();release();";
  expect(data.html).toContain(hook);
  const broken=data.html.replace(hook,"globalThis.scans=(globalThis.scans||0)+1;if(globalThis.scans>1)throw Error('source scheduling failed');"+hook);
  const found=await show(broken);
  expect(found.failure).toBe('source scheduling failed');
  expect(await page.evaluate(()=>globalThis.scans)).toBe(2);
  const retry="failedTurn(entry,turn.error)";
  expect(broken).toContain(retry);
  html=broken.replace(retry,"turn(apply({failure:['error',turn.error.message,'']}))");body=data.rows;status=200;
  await page.goto(server.url.href);await page.waitForTimeout(100);
  expect(await page.evaluate(()=>globalThis.scans)).toBeGreaterThan(2);
});
