import {beforeAll,afterAll,test,expect} from 'bun:test';
import {mkdtempSync,rmSync,readFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';
let browser,server,temp,mode='development',scanSeed=false,indexSeed=false,staleSeed=false,activationGate,activationCode;
beforeAll(async()=>{
 temp=mkdtempSync(resolve(tmpdir(),'exact-omitted-'));
 const child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','omitted','publication_fixtures'],{env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_OMITTED_PUBLICATIONS:temp},stdout:'inherit',stderr:'inherit'});
 expect(await child.exited).toBe(0);
 server=Bun.serve({port:0,fetch:async request=>{
  if(new URL(request.url).pathname==='/activation.js'){await activationGate;return new Response(activationCode,{headers:{'content-type':'text/javascript'}})}
  const path=resolve(temp,mode,'.'+new URL(request.url).pathname.replace(/\/$/,'/index.html'));
  let body=readFileSync(path);
  if(activationGate&&!path.endsWith('.js')){const text=body.toString(),script=[...text.matchAll(/<script>([\s\S]*?)<\/script>/g)];expect(script.length,'one activation script').toBe(1);activationCode=script[0][1];body=text.replace(script[0][0],'<script src="/activation.js"></script>');}
  if(staleSeed&&!path.endsWith('.js')){const text=body.toString(),anchor='if(changed)hostIndex();';expect(text.split(anchor).length-1,'stale index seed anchor').toBe(1);body=text.replace(anchor,'if(changed){}');}
  if(indexSeed&&!path.endsWith('.js')){const text=body.toString(),anchor='if(changed)hostIndex();';expect(text.split(anchor).length-1,'index seed anchor').toBe(1);body=text.replace(anchor,'hostIndex();');}
  if(scanSeed&&!path.endsWith('.js')){
   const text=body.toString(),anchor='    hostStyleVisits++;\n    const first=numeric';
   expect(text.split(anchor).length-1,'scan seed anchor').toBe(1);
   body=text.replace(anchor,'    for(const node of hostNodes)hostStyleVisits++;\n'+anchor);
  }
  return new Response(body,{headers:{'content-type':path.endsWith('.js')?'text/javascript':'text/html'}});
 }});
 browser=await cdpBrowser();
},180000);
afterAll(async()=>{await browser?.close();server?.stop(true);if(temp)rmSync(temp,{recursive:true,force:true})});
async function page(check,publication='development',ready){
 mode=publication;const {targetId,sessionId}=await browser.page();const send=(m,p={})=>browser.cdp.send(m,p,sessionId);
 const e=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value};
 try{await send('Page.enable');await send('Page.navigate',{url:server.url.href});await fixtureReady({evaluate:e},'omitted starter',ready??`!!document.querySelector('[data-testid]')${publication!=='release'?"&&!!document.body.sessionHost":''}`);return await check(e,send)}finally{await browser.cdp.send('Target.closeTarget',{targetId})}
}
function chain(trace){expect(trace[0].origin.kind,'omitted accent chain').toBe('omitted');expect(trace[0].origin.record.token).toBe('control.accent');expect(trace[0].origin.record.dial).toBe('accent');expect(trace[0].origin.default).toEqual({kind:'default',owner:'css'})}
test('web style explains the starters omitted accent',()=>page(async e=>{const t=await e(`document.body.sessionHost.styleTrace('starter-primary','text_color')`);chain(t);expect(t[0].origin).toEqual(JSON.parse(readFileSync(resolve(temp,'engine.json'),'utf8'))[0].origin);const seed=structuredClone(t);seed[0].origin=seed[0].origin.default;expect(()=>chain(seed)).toThrow('omitted accent chain')}));
for(const publication of ['release','development'])test(`${publication} omitted accent keeps the default before and after a real click`,()=>page(async(e,send)=>{const before=await e(`getComputedStyle(document.querySelector('[data-testid=starter-primary]')).color`);await click(e,send,'starter-primary');expect(await e(`document.querySelector('[data-testid=starter-count]').textContent`)).toBe('1 action');expect(await e(`getComputedStyle(document.querySelector('[data-testid=starter-primary]')).color`)).toBe(before)},publication));

function law(result){expect(result.visits,'one lookup and three chain records').toBe(4)}
for(const selection of ['static','live','routes-scroll'])for(const kind of ['nodes','dials'])for(const count of [8,64,512])test(`indexed ${selection} ${kind}=${count}`,()=>page(async(e,send)=>{
 const mounted=await e(`document.querySelectorAll('[data-site]').length`),initialIndex=await e(`document.body.sessionHost.styleIndexVisits()`),initialMutations=await e(`document.body.sessionHost.styleMutationVisits()`);expect(initialIndex).toBeLessThanOrEqual(4*mounted);
 const query=()=>e(`(()=>{const host=document.body.sessionHost,start=performance.now();const trace=host.styleTrace('primary','text_color');return {trace,visits:host.styleVisits(),ms:performance.now()-start}})()`);
 const cold=await query();chain(cold.trace);law(cold);expect(await e(`document.body.sessionHost.styleIndexVisits()`)).toBe(initialIndex);
 // A provenance query does no DOM scan, even when the retained nodes precede it.
 await e(`globalThis.savedQuery=Element.prototype.querySelectorAll;Element.prototype.querySelectorAll=function(){throw Error('query scanned mounted nodes')}`);
 try{law(await query())}finally{await e(`Element.prototype.querySelectorAll=savedQuery`)}
 if(selection!=='static'){await click(e,send,'primary');expect(await e(`document.querySelector('[data-testid=count]').textContent`)).toBe('1');const live=await query();law(live);expect(live.trace[0].origin).toEqual(cold.trace[0].origin);expect(await e(`document.body.sessionHost.styleIndexVisits()`)).toBe(initialIndex);expect((await e(`document.body.sessionHost.styleMutationVisits()`))-initialMutations).toBeLessThanOrEqual(16)}
 console.info(`provenance query ${selection} ${kind}=${count} visits=${cold.visits} ms=${cold.ms}`);
},`${selection}-${kind}-${count}`));
test('a scan once seed fails the same query law for its excess visits',async()=>{
 scanSeed=true;
 try{await page(async e=>{const result=await e(`(()=>{const host=document.body.sessionHost;const trace=host.styleTrace('primary','text_color');return {trace,visits:host.styleVisits()}})()`);chain(result.trace);expect(result.visits).toBeGreaterThan(8);expect(()=>law(result)).toThrow('one lookup and three chain records')},'live-nodes-8')}finally{scanSeed=false}
});
for(const [name,reason] of [['two-hop','dial-provenance.chain'],['when','dial-provenance.when']])test(`web ${name} omission refuses by name after the real page loads`,()=>page(async e=>{
 expect(await e(`(()=>{try{document.body.sessionHost.styleTrace('primary','text_color');return 'accepted'}catch(error){return error.message}})()`)).toContain(reason);
 expect(await e(`document.querySelector('[data-testid=primary]').textContent`)).toBe('Action');
},name));
test('web computed mix over a literal dial keeps its emitted token',()=>page(async e=>{const trace=await e(`document.body.sessionHost.styleTrace('primary','text_color')`);expect(trace[0].origin.kind).toBe('token');expect(trace[0].origin.name).toBe('control.accent')},'computed-literal'));

async function click(e,send,id){const [x,y]=await e(`(()=>{const n=document.querySelector('[data-testid=${id}]');n.scrollIntoView({block:'center'});const b=n.getBoundingClientRect();return [b.x+b.width/2,b.y+b.height/2]})()`);for(const type of ['mousePressed','mouseReleased'])await send('Input.dispatchMouseEvent',{type,x,y,button:'left',clickCount:1})}
for(const publication of ['release','development'])test(`${publication} first paint and activated presentation agree`,async()=>{
 let activate;activationGate=new Promise(resolve=>activate=resolve);
 try{await page(async e=>{const read=()=>e(`(()=>{const n=document.querySelector('[data-testid=starter-primary]');return [getComputedStyle(n).color,n.textContent,document.querySelector('[data-testid=starter-count]').textContent]})()`);const cold=await read();activate();await fixtureReady({evaluate:e},'activated starter',`document.readyState==='complete'${publication==='development'?"&&!!document.body.sessionHost":''}`);expect(await read()).toEqual(cold)},publication,`!!document.querySelector('[data-testid=starter-primary]')`)}finally{activate();activationGate=undefined}
});
test('web omitted radius expansion refuses by name',()=>page(async e=>{for(const property of ['border_radius_top_left','border_radius_top_right','border_radius_bottom_left','border_radius_bottom_right'])expect(await e(`(()=>{try{document.body.sessionHost.styleTrace('starter-primary',${JSON.stringify(property)});return 'accepted'}catch(error){return error.message}})()`)).toContain('dial-provenance.kind')}));

function scalarIndexLaw(work){expect(work,'scalar edits retain the node index').toBe(0)}
test('an index refresh on a scalar edit fails its own retained-state law',async()=>{
 indexSeed=true;try{await page(async(e,send)=>{const before=await e(`document.body.sessionHost.styleIndexVisits()`);await click(e,send,'primary');expect(await e(`document.querySelector('[data-testid=count]').textContent`)).toBe('1');const work=(await e(`document.body.sessionHost.styleIndexVisits()`))-before;expect(work).toBeGreaterThan(0);expect(()=>scalarIndexLaw(work)).toThrow('scalar edits retain the node index')},'live-nodes-64')}finally{indexSeed=false}
});


async function add(e){await e(`(async()=>{const primary=document.querySelector('[data-testid=primary]'),node=primary.cloneNode(true);node.dataset.testid='added';primary.before(node);await new Promise(queueMicrotask)})()`)}
for(const kind of ['nodes','dials'])for(const count of [8,64,512])test(`structural index ${kind}=${count}`,()=>page(async e=>{
 for(const shown of [true,false]){
  const before=await e(`({index:document.body.sessionHost.styleIndexVisits(),mutations:document.body.sessionHost.styleMutationVisits(),time:performance.now()})`);
  if(shown)await add(e);else await e(`(async()=>{document.querySelector('[data-testid=added]').remove();await new Promise(queueMicrotask)})()`);
  expect(await e(`!!document.querySelector('[data-testid=added]')`)).toBe(shown);
  const work=await e(`({index:document.body.sessionHost.styleIndexVisits(),mutations:document.body.sessionHost.styleMutationVisits(),nodes:document.querySelectorAll('[data-site]').length,time:performance.now()})`);
  expect(work.index-before.index).toBe(2*work.nodes);expect(work.mutations-before.mutations).toBeLessThanOrEqual(16);
  const query=await e(`(()=>{const host=document.body.sessionHost,trace=host.styleTrace('primary','text_color');return {trace,visits:host.styleVisits(),node:[...document.querySelectorAll('[data-site]')].indexOf(document.querySelector('[data-testid=primary]'))}})()`);
  chain(query.trace);law(query);expect(query.trace[0].node).toBe(query.node);
  if(shown)chain(await e(`document.body.sessionHost.styleTrace('added','text_color')`));
  console.info(`style index ${kind}=${count} added=${shown} records=${work.mutations-before.mutations} index=${work.index-before.index} ms=${work.time-before.time}`);
 }
},`live-${kind}-${count}`));
test('a missed structural refresh refuses the added node after it is mounted',async()=>{
 staleSeed=true;try{await page(async e=>{await add(e);expect(await e(`!!document.querySelector('[data-testid=added]')`)).toBe(true);await expect(e(`document.body.sessionHost.styleTrace('added','text_color')`)).rejects.toThrow('No mounted node added')},'live-nodes-8')}finally{staleSeed=false}
});
