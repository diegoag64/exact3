import {beforeAll,afterAll,test,expect} from 'bun:test';
import {readFileSync,mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';
let temp,browser,server,html,streaming=false;
function once(s,from,to){if(s.split(from).length!==2)throw Error('viewport seed needs exactly one anchor: '+from);return s.replace(from,to);}
beforeAll(async()=>{
 temp=mkdtempSync(resolve(tmpdir(),'exact-viewport-'));
 server=Bun.serve({port:0,fetch:req=>{if(new URL(req.url).pathname.startsWith('/enable/'))return Response.json('ready');const body=html;if(streaming){const at=body.lastIndexOf('<script>'),encoder=new TextEncoder();return new Response(new ReadableStream({start(controller){controller.enqueue(encoder.encode(body.slice(0,at)));setTimeout(()=>{controller.enqueue(encoder.encode(body.slice(at)));controller.close();},200);}}),{headers:{'content-type':'text/html','cache-control':'no-store'}});}return new Response(body,{headers:{'content-type':'text/html','cache-control':'no-store'}});}});
 const child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','viewport','--','--skip','viewport_bytes_and_seeded_growth'],{env:{...process.env,EXACT_VIEWPORT_OUTPUT:temp,EXACT_VIEWPORT_ORIGIN:server.url.origin},stdout:'inherit',stderr:'inherit'});
 expect(await child.exited).toBe(0);

 browser=await cdpBrowser();
},120000);
afterAll(async()=>{await browser?.close();server?.stop(true);if(temp)rmSync(temp,{recursive:true,force:true});});
async function page(name,width,check,seed=s=>s,options={}){
 for(const variant of [name,name+'-two'])await onePage(variant,width,check,seed,options);
}
async function onePage(name,width,check,seed=s=>s,options={}){
 html=seed(readFileSync(resolve(temp,name+'.html'),'utf8'));
 if(options.door)html=exposeDoor(html);
 if(false)html='<!doctype html><html><head><meta name="viewport" content="width=device-width,initial-scale=1"></head><body style="margin:0"><div id="mount" style="width:'+width+'px;height:333px;'+(options.mountStyle||'')+'">'+html+'</div></body></html>';
 const {targetId,sessionId}=await browser.page(),send=(m,p={})=>browser.cdp.send(m,p,sessionId);
 const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
 try{
  await send('Page.enable');await send('Runtime.enable');
  if(options.inject)await send('Page.addScriptToEvaluateOnNewDocument',{source:options.inject});
  if(options.scriptDisabled)await send('Emulation.setScriptExecutionDisabled',{value:true});
  if(options.print)await send('Emulation.setEmulatedMedia',{media:'print'});
  if(options.safeArea)await send('Emulation.setSafeAreaInsetsOverride',{insets:options.safeArea});
  await send('Emulation.setDeviceMetricsOverride',{width,height:600,deviceScaleFactor:1,mobile:false});
  await send('Page.addScriptToEvaluateOnNewDocument',{source:`globalThis.viewportErrors=[];addEventListener('error',e=>viewportErrors.push(e.message));globalThis.viewportSeen=[];globalThis.viewportFirstFrame=null;const sample=()=>{for(const n of document.querySelectorAll('[data-testid=size]'))if(getComputedStyle(n).visibility!=='hidden'){viewportSeen.push(n.textContent);globalThis.viewportFirstFrame??=[n.textContent];}if(document.readyState!=='complete')requestAnimationFrame(sample);};requestAnimationFrame(sample);globalThis.viewportCLS=0;new PerformanceObserver(list=>{for(const e of list.getEntries())if(!e.hadRecentInput)viewportCLS+=e.value;}).observe({type:'layout-shift',buffered:true});`});
  await send('Page.addScriptToEvaluateOnNewDocument',{source:`globalThis.guardAdded=0;globalThis.viewportPaints=[];new MutationObserver(records=>{for(const record of records)for(const node of record.addedNodes)if(node.nodeType===1&&node.matches('style[data-exact-viewport-pending]'))guardAdded++;}).observe(document,{childList:true,subtree:true});const capture=()=>{const content=document.querySelector('[data-testid=content]');if(content&&getComputedStyle(content).visibility==='visible')viewportPaints.push({sidebar:document.querySelectorAll('[data-testid=sidebar]').length,at:performance.now()});if(document.readyState!=='complete')requestAnimationFrame(capture);};requestAnimationFrame(capture);`});
  await send('Page.navigate',{url:server.url.href});
  await fixtureReady({evaluate},name,`document.readyState==='complete'`);
  if(!options.scriptDisabled)await frames(evaluate);
  return await check(evaluate,send,name);
 }finally{await browser.cdp.send('Target.closeTarget',{targetId});}
}
function exposeDoor(html){return once(html,'platformFirst();',"platformFirst();r.viewportDoor={deliver:complete,capabilities:[platformCapability],get verdict(){return verdict},get observation(){return {sequence:platformEntry.sequence,values:resources.filter(row=>row.platform).map(row=>row.value),observed:resources.filter(row=>row.platform).map(row=>row.platform.observed)}}};");}
const frames=e=>e('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))');
const visible=`id=>[...document.querySelectorAll('[data-testid="'+id+'"]')].filter(n=>n.getClientRects().length)`;
async function cold(name,width,seed){return page(name,width,async e=>{
 const value=await e(`(()=>{const q=${visible};return {content:q('content').map(n=>n.textContent),sidebar:q('sidebar').length,style:q('style').map(n=>getComputedStyle(n).color),size:q('size').map(n=>n.textContent),first:viewportFirstFrame,cls:viewportCLS,errors:viewportErrors};})()`);
 expect(value.errors).toEqual([]);expect(value.cls).toBe(0);
 if(name.startsWith('presence')){expect(value.content).toEqual(['Content']);expect(value.sidebar).toBe(width>=640?1:0);}
 if(name.startsWith('style'))expect(value.style).toEqual([width>=640?'rgb(255, 0, 0)':'rgb(0, 0, 255)']);
 if(name.startsWith('data')){const expected=width+','+(name.includes('embed')?333:600);expect(value.size).toEqual([expected]);expect(value.first).toEqual([expected]);}
 return value;
 },seed);}
async function refuses(check,seed){let applied=0;await expect(check(s=>{const next=seed(s);if(next===s)throw Error('viewport seed changed nothing');applied++;return next;})).rejects.toThrow();expect(applied).toBeGreaterThan(0);}
async function layoutAcceptance(seed=s=>s){
 for(const name of ['data','data-dev'])await page(name,800,async(e,send)=>{
  expect(await e(`document.querySelector('[data-testid=size]').textContent`)).toBe('800,600');
  await e(`document.documentElement.style.cssText='overflow:scroll;width:399.5px';dispatchEvent(new Event('resize'));`);await frames(e);
  expect(await e(`document.querySelector('[data-testid=size]').textContent`)).toBe('800,600');
  expect(await e(`document.documentElement.clientHeight<innerHeight`)).toBe(true);
  await send('Emulation.setDeviceMetricsOverride',{width:640,height:480,deviceScaleFactor:1,mobile:false});await frames(e);
  expect(await e(`document.querySelector('[data-testid=size]').textContent`)).toBe('640,480');
  expect(await e('viewportErrors')).toEqual([]);
 },seed);
}
test('layout viewport includes classic scrollbars and ignores document CSS widths',async()=>{await layoutAcceptance();},60000);
test('content-box measurement seed fails the same viewport acceptance',async()=>{
 await refuses(layoutAcceptance,s=>once(s,'read:()=>[innerWidth,innerHeight]','read:()=>[document.documentElement.clientWidth,document.documentElement.clientHeight]'));
},60000);
const lifetimeProbe=`globalThis.viewportListeners=[];const add=globalThis.addEventListener,remove=globalThis.removeEventListener;globalThis.addEventListener=function(type,callback,...rest){if(['resize','scroll','orientationchange','geometrychange','change'].includes(type))viewportListeners.push({type,callback,live:true});return add.call(this,type,callback,...rest);};globalThis.removeEventListener=function(type,callback,...rest){for(const row of viewportListeners)if(row.type===type&&row.callback===callback)row.live=false;return remove.call(this,type,callback,...rest);};globalThis.liveViewportListeners=()=>viewportListeners.filter(v=>v.live).map(v=>v.type);globalThis.viewportSamplesProbe=0;`;
async function lifetimeAcceptance(seed=s=>s){
 for(const name of ['data','data-dev'])await page(name,630,async e=>{
  expect(await e('liveViewportListeners()')).toEqual(['resize']);
  await e(`globalThis.sampleBase=viewportSamplesProbe;dispatchEvent(new Event('resize'));dispatchEvent(new Event('resize'));`);await frames(e);
  expect(await e('viewportSamplesProbe-sampleBase')).toBe(1);
  await e('globalThis.sampleBase=viewportSamplesProbe');await frames(e);await frames(e);
  expect(await e('viewportSamplesProbe-sampleBase')).toBe(0);
  await e(`dispatchEvent(new PageTransitionEvent('pageshow',{persisted:true}));`);await frames(e);
  expect(await e('viewportSamplesProbe-sampleBase')).toBe(1);
  await e(`dispatchEvent(new Event('resize'));document.body.dispatchEvent(new Event('exact-retire'));globalThis.sampleBase=viewportSamplesProbe;`);await frames(e);
  expect(await e('viewportSamplesProbe-sampleBase')).toBe(0);
  expect(await e('liveViewportListeners()')).toEqual([]);
  expect(await e(`document.body.viewportDoor.deliver(document.body.viewportDoor.capabilities[0],{kind:'Platform',sequence:999,values:[[0,[900,600]]]})`)).toBe('OwnerGone');
  expect(await e('viewportErrors')).toEqual([]);
 },s=>once(seed(s),'function platformRead(row){','function platformRead(row){viewportSamplesProbe++;'),{door:true,inject:lifetimeProbe});
}
test('one resize subscription coalesces frames, stays idle, restores and retires',async()=>{await lifetimeAcceptance();},60000);
test('a leaked subscription and a lost final sample fail lifecycle acceptance',async()=>{
 for(const seed of [s=>once(s,"removeEventListener('resize',platformChanged);","void 0;"),s=>once(s,'platformFrame=requestAnimationFrame(()=>platformSample())','platformFrame=requestAnimationFrame(()=>{})')])await refuses(lifetimeAcceptance,seed);
},60000);
async function duringCommitAcceptance(seed=s=>s){
 for(const name of ['data','data-dev'])await page(name,630,async e=>{
  await e(`globalThis.beforeTurns=document.body.turnWork?.turns;globalThis.resizeOnCommit=true;document.querySelector('[data-testid=add]').click();`);await frames(e);
  expect(await e(`document.querySelector('[data-testid=size]').textContent`)).toBe('902,600');
  if(name.startsWith('data-dev'))expect(await e('document.body.turnWork.turns-beforeTurns')).toBe(2);
  expect(await e('viewportErrors')).toEqual([]);
 },s=>once(seed(s),'function commitView(){',`function commitView(){if(globalThis.resizeOnCommit){resizeOnCommit=false;Object.defineProperty(globalThis,'innerWidth',{configurable:true,value:901});dispatchEvent(new Event('resize'));Object.defineProperty(globalThis,'innerWidth',{configurable:true,value:902});dispatchEvent(new Event('resize'));}`));
}
test('two resizes during a commit deliver the final size in one following turn',async()=>{await duringCommitAcceptance();},60000);
test('discarding events during a commit fails final-value acceptance',async()=>{
 await refuses(duringCommitAcceptance,s=>once(s,'function platformChanged(){','function platformChanged(){if(globalThis.resizeOnCommit===false)return;'));
},60000);
async function adoptionAcceptance(seed=s=>s){
 for(const name of ['ratio','ratio-dev'])await page(name,800,async e=>{
  expect(await e('viewportErrors')).toEqual([]);
  expect(await e(`globalThis.adoptedRatio`)).toBe(String(100/390));
  expect(await e(`document.querySelector('[data-testid=ratio]').textContent`)).toBe('0.125');
  expect(await e('document.body.viewportDoor.verdict')).toBe('Accepted');
 },s=>once(seed(s),'adopt(r,view());',`adopt(r,view());globalThis.adoptedRatio=r.querySelector('[data-testid=ratio]').textContent;`),{door:true});
}
test('adoption uses the baked nonzero size and the first measured turn enters the door',async()=>{await adoptionAcceptance();},60000);
test('zero-size adoption seed fails the same ratio acceptance',async()=>{
 await refuses(adoptionAcceptance,s=>once(s,'adopt(r,view());',"for(const row of resources)if(row.platform)row.value=row.value.map(()=>0);adopt(r,view());"));
},60000);
async function observationAcceptance(seed=s=>s){
 for(const name of ['refused','refused-dev'])await page(name,480,async(e,send)=>{
  const before=await e('document.body.viewportDoor.observation');
  const turns=await e('document.body.turnWork?.turns');
  for(const width of [640,641,642]){
   await send('Emulation.setDeviceMetricsOverride',{width,height:600,deviceScaleFactor:1,mobile:false});await frames(e);
   expect(await e('document.body.viewportDoor.verdict')).toBe('CommitRefused');
   expect(await e('document.body.viewportDoor.observation')).toEqual(before);
  }
  if(name==='refused-dev')expect(await e('document.body.turnWork.turns')).toBe(turns+1);
  await e(`document.querySelector('[data-testid=fix]').click()`);
  expect(await e('document.body.viewportDoor.verdict')).toBe('Accepted');
  expect(await e(`document.querySelector('[data-testid=class]').textContent`)).toBe('Wide');
  const after=await e('document.body.viewportDoor.observation');
  expect(after.sequence).toBeGreaterThan(before.sequence);
  expect(after.values).toEqual([[642]]);expect(after.observed).toEqual([[642]]);
 },seed,{door:true});
}
test('refused observations roll back every published record and repair without another resize',async()=>{await observationAcceptance();},60000);
test('shared rollback records, early sequences and per-pixel refusal retries fail observation acceptance',async()=>{
 for(const seed of [
  s=>once(s,'platform:{...r.platform}','platform:r.platform'),
  s=>once(s,'platformSequence=Math.max(platformSequence,reply.sequence);','resources[platformRows[0]].platform.sequence=reply.sequence;platformSequence=Math.max(platformSequence,reply.sequence);'),
  s=>once(s,'platformAttempted.get(index)','row.platform.key(row.platform.observed)'),
 ])await refuses(observationAcceptance,seed);
},60000);
async function leafAcceptance(seed=s=>s){
 for(const size of [8,64])for(const suffix of ['', '-dev'])await page('leaf-'+size+suffix,800,async(e,send)=>{
  expect(await e('viewportErrors')).toEqual([]);
  await e(`globalThis.firstRow=document.querySelector('[data-testid=retained]');globalThis.foreign=document.createElement('aside');foreign.textContent='Host';const start=firstRow.previousSibling;if(start?.nodeType!==Node.COMMENT_NODE)throw Error('list range missing');start.before(foreign);document.querySelector('[data-testid=edit]').click();`);
  expect(await e('viewportErrors')).toEqual([]);
  expect(await e('document.body.viewportDoor.verdict')).toBe('Accepted');
  expect(await e(`document.querySelector('[data-testid=label]').textContent`)).toBe('After');
  expect(await e(`Array.from(document.querySelectorAll('[data-testid=retained]'),n=>n.textContent)`)).toEqual(Array(size).fill('After'));
  expect(await e(`foreign.isConnected&&foreign.compareDocumentPosition(firstRow)===Node.DOCUMENT_POSITION_FOLLOWING&&firstRow===document.querySelector('[data-testid=retained]')`)).toBe(true);
  const before=await e('({...primitiveWork})'),scans=await e('document.body.turnWork?.domScans');
  await send('Emulation.setDeviceMetricsOverride',{width:480,height:600,deviceScaleFactor:1,mobile:false});await frames(e);
  expect(await e(`foreign.compareDocumentPosition(firstRow)===Node.DOCUMENT_POSITION_FOLLOWING`)).toBe(true);
  const after=await e('({...primitiveWork})');
  expect(Object.fromEntries(Object.keys(before).map(key=>[key,after[key]-before[key]]))).toEqual({turns:1,bindings:2,rows:0,samples:1,writes:2});
  if(scans!==undefined)expect(await e('document.body.turnWork.domScans')-scans).toBeLessThanOrEqual(2*7+1);
 },s=>countPrimitives(seed(s)),{door:true,inject:primitiveProbe});
}
test('scalar leaf edits compose with retained ranges and a foreign preceding node',async()=>{await leafAcceptance();},60000);
test('an incomplete leaf adapter fails the same scalar edit acceptance',async()=>{
 await refuses(leafAcceptance,s=>once(s,'firstChild:node,physical:node.parentNode,insertBefore(child,before){node.parentNode.insertBefore(child,before)}', 'physical:node.parentNode'));
},60000);
async function paintAcceptance(kind,seed=s=>s){
 const name=kind==='refused'?'refused':kind==='agree'||kind==='differ'?'presence':'data';
 const width=kind==='agree'?480:960;
 streaming=true;
 try {await page(name,width,async e=>{
  if(kind==='agree'){
   expect(await e('guardAdded')).toBe(0);
   expect(await e(`viewportPaints.some(frame=>frame.at<activationAt&&frame.sidebar===0)`)).toBe(true);
   expect(await e(`performance.getEntriesByType('paint').find(p=>p.name==='first-contentful-paint').startTime<activationAt`)).toBe(true);
  }else if(kind==='differ'){
   expect(await e('guardAdded')).toBe(1);
   expect(await e('viewportPaints.length')).toBeGreaterThan(0);
   expect(await e('viewportPaints.every(frame=>frame.sidebar===1)')).toBe(true);
   expect(await e('viewportCLS')).toBe(0);
  }else {
   if(kind==='missing')await e('new Promise(resolve=>setTimeout(resolve,1100))');
   if(kind==='print')expect(await e(`viewportSeen.includes('390,844')`)).toBe(true);
   if(kind==='noscript')expect(await e(`document.querySelector('[data-testid=size]').textContent`)).toBe('390,844');
   expect(await e(`getComputedStyle(document.body).visibility`)).toBe('visible');
   expect(await e(`getComputedStyle(document.querySelector('[data-testid=${kind==='refused'?'fix':'count'}]')).visibility`)).toBe('visible');
   if(kind==='refused')expect(await e('document.body.viewportDoor.verdict')).toBe('CommitRefused');
  }
  expect(await e(`document.querySelectorAll('style[data-exact-viewport-pending]').length`)).toBe(0);
 },s=>{
  s=seed(s);
  if(kind==='missing')return s.slice(0,s.lastIndexOf('<script>'));
  if(kind==='error')return once(s,'const r=document.currentScript.parentElement;',"const r=document.currentScript.parentElement;throw Error('activation seed');");
  return once(s,'adopt(r,view());', 'globalThis.activationAt=performance.now();adopt(r,view());');
 },{door:kind==='refused',scriptDisabled:kind==='noscript',print:kind==='print'});
 }finally{streaming=false;}
}
test('equal comparison answers paint the snapshot without a guard or delayed first contentful paint',async()=>{await paintAcceptance('agree');},60000);
test('different comparison answers never paint the baked arm and have zero activation shift',async()=>{await paintAcceptance('differ');},60000);
test('the mount is revealed after refusal, activation error, missing activation, without script and in print',async()=>{
 for(const kind of ['refused','error','missing','noscript','print'])await paintAcceptance(kind);
},60000);
test('paint, reveal, fallback, print and guard-removal seeds fail their unchanged checks',async()=>{
 const seeds=[
  ['agree',s=>once(s,'if(!((innerWidth>=640)!==false))return;','if(false)return;')],
  ['differ',s=>once(s,'visibility:hidden!important','visibility:visible!important')],
  ['refused',s=>once(s,'r._viewportReveal?.();','')],
  ['error',s=>once(s,"addEventListener('error',reveal);",'')],
  ['missing',s=>once(s,'timer=setTimeout(reveal,1000)','timer=setTimeout(()=>{},1000)')],
  ['noscript',s=>s.replace('<body>','<body style="visibility:hidden">')],
  ['print',s=>once(s,'@media screen{body,body *','@media all{body,body *')],
  ['differ',s=>once(s,'guard.remove();','void guard;')],
 ];
 for(const [kind,seed]of seeds)await refuses(s=>paintAcceptance(kind,s),seed);
},60000);
const primitiveProbe=`globalThis.primitiveWork={turns:0,bindings:0,rows:0,samples:0,writes:0};for(const [proto,name]of [[CharacterData.prototype,'data'],[Node.prototype,'textContent']]){const descriptor=Object.getOwnPropertyDescriptor(proto,name);Object.defineProperty(proto,name,{...descriptor,set(value){if(this.isConnected&&document.body?.contains(this))primitiveWork.writes++;return descriptor.set.call(this,value);}});}for(const [proto,name]of [[Element.prototype,'setAttribute'],[Node.prototype,'insertBefore'],[Element.prototype,'remove'],[CharacterData.prototype,'remove']]){const original=proto[name];proto[name]=function(...args){if(this.isConnected&&document.body?.contains(this))primitiveWork.writes++;return original.apply(this,args);};}`;
function countPrimitives(s){
 s=once(s,'function turn(body){','function turn(body){primitiveWork.turns++;');
 s=once(s,'function kept(id,key,inputs,compute){','function kept(id,key,inputs,compute){const uncounted=compute;compute=()=>{if(id.startsWith("binding:"))primitiveWork.bindings++;return uncounted();};');
 s=once(s,'rows.flatMap(v=>{','rows.flatMap(v=>{primitiveWork.rows++;');
 return once(s,'function platformRead(row){','function platformRead(row){primitiveWork.samples++;');
}
async function costAcceptance(seed=s=>s){
 const results=[];
 for(const size of [8,64])for(const release of [false,true])await page('work-'+size+(release?'-release':''),630,async(e,send,variant)=>{
  const startup=await e('({...primitiveWork,ms:performance.now()})');
  expect(startup.rows).toBeLessThanOrEqual(2*size);expect(startup.bindings).toBeLessThanOrEqual(4*size+32);expect(startup.turns).toBe(1);expect(startup.writes).toBeLessThanOrEqual(20*size+64);
  const rows=[],scanBase=await e('document.body.turnWork?{patch:document.body.turnWork.patchRows,scans:document.body.turnWork.domScans}:null');
  for(const width of [631,639,640,641,720,799,800,801]){
   const before=await e('({...primitiveWork})'),start=performance.now();
   await send('Emulation.setDeviceMetricsOverride',{width,height:600,deviceScaleFactor:1,mobile:false});await frames(e);
   const after=await e('({...primitiveWork})'),crossing=width===640||width===800;
   const delta=Object.fromEntries(Object.keys(before).map(key=>[key,after[key]-before[key]]));
   const scans=await e('document.body.turnWork?{patch:document.body.turnWork.patchRows,scans:document.body.turnWork.domScans}:null');
   if(scans){const prior=rows.at(-1)?.scans||scanBase;expect(scans.patch-prior.patch).toBeLessThanOrEqual(crossing?12:0);expect(scans.scans-prior.scans).toBeLessThanOrEqual(crossing?2*5:0);}
   rows.push({width,...delta,scans,ms:performance.now()-start});
   expect(delta).toEqual({turns:crossing?1:0,bindings:crossing?2:0,rows:0,samples:1,writes:crossing?1:0});
  }
  const before=await e('({...primitiveWork})');await frames(e);await frames(e);
  expect(await e('({...primitiveWork})')).toEqual(before);
  expect(await e(`document.querySelector('[data-testid=class]').textContent+','+document.querySelector('[data-testid=second]').textContent`)).toBe('Wide,Large');
  expect(await e('viewportErrors')).toEqual([]);
  results.push({size,release,roots:variant.endsWith('-two')?2:1,startup,rows});
 },s=>countPrimitives(seed(s)),{inject:primitiveProbe});
 console.info('VIEWPORT_COST='+JSON.stringify(results));
}
test('crossings cost one turn, two changed bindings, one DOM write and zero retained row visits',async()=>{await costAcceptance();},60000);
test('per-frame sampling, retained-row walking, duplicate turns and extra DOM writes exceed the same law',async()=>{
 const seeds=[
  s=>once(s,'function platformSample(first=false){platformFrame=null;','function platformSample(first=false){platformFrame=null;platformChanged();'),
  s=>once(s,"const value=kept('viewport-list:'+id,key,inputs,compute)","const value=(bindingCache.delete(identity),kept('viewport-list:'+id,key,inputs,compute))"),
  s=>once(s,'return turn(()=>{});','const result=turn(()=>{});turn(()=>{});return result;'),
  s=>once(s,'node._text.data=value;','node._text.data=value;node._text.data=value;'),
  s=>once(s,'function viewportOld(parent){',"function viewportOld(parent){for(const ignored of parent.children||[])$work.domScans++;"),
 ];
 for(const seed of seeds)await refuses(costAcceptance,seed);
},60000);
async function refusedCostAcceptance(seed=s=>s){
 for(const size of [8,64])for(const release of [false,true])await page('refused-list-'+size+(release?'-release':''),480,async(e,send)=>{
  const before=await e('({...primitiveWork})'),start=performance.now();
  for(const width of [640,641,642]){await send('Emulation.setDeviceMetricsOverride',{width,height:600,deviceScaleFactor:1,mobile:false});await frames(e);}
  const after=await e('({...primitiveWork})');
  expect(after.turns-before.turns).toBe(1);expect(after.rows-before.rows).toBe(0);expect(after.writes-before.writes).toBe(0);expect(after.bindings-before.bindings).toBeLessThanOrEqual(2);
  console.info('VIEWPORT_REFUSAL_COST='+JSON.stringify({size,release,turns:after.turns-before.turns,rows:after.rows-before.rows,bindings:after.bindings-before.bindings,writes:after.writes-before.writes,ms:performance.now()-start}));
  await e(`document.querySelector('[data-testid=fix]').click()`);
  expect(await e(`document.querySelector('[data-testid=class]').textContent`)).toBe('Wide');
  expect(await e(`document.querySelectorAll('[data-testid=retained]').length`)).toBe(size);
 },s=>countPrimitives(seed(s)),{inject:primitiveProbe});
}
test('a refused crossing attempts once and visits no retained row at either size',async()=>{await refusedCostAcceptance();},60000);
test('discarding retained ranges on refusal fails the same attempted-publication law',async()=>{
 await refuses(refusedCostAcceptance,s=>once(s,'function viewportRollback(){','function viewportRollback(){viewportRegions.clear();'));
},60000);
test('gated viewport resources settle after size and real request inputs',async()=>{
 for(const name of ['gated','gated-dev','keyed-gate','keyed-gate-dev'])await page(name,800,async(e,send)=>{
  await fixtureReady({evaluate:e},name,`document.querySelector('[data-testid=measured]').textContent==='800'||viewportErrors.length>0`);
  expect(await e('viewportErrors')).toEqual([]);
  expect(await e(`document.querySelector('[data-testid=measured]').textContent`)).toBe('800');
  await send('Emulation.setDeviceMetricsOverride',{width:960,height:600,deviceScaleFactor:1,mobile:false});await frames(e);
  expect(await e(`document.querySelector('[data-testid=measured]').textContent`)).toBe('960');
 },s=>s);
},60000);
test('displayed dimensions compare actual sizes and never paint baked numbers',async()=>{
 streaming=true;
 try{for(const name of ['data','data-dev'])await page(name,480,async e=>{
  expect(await e('viewportErrors')).toEqual([]);
  expect(await e('guardAdded')).toBe(1);
  expect(await e('viewportSeen.length')).toBeGreaterThan(0);
  expect(await e(`viewportSeen.every(size=>size==='480,600')`)).toBe(true);
  expect(await e('viewportCLS')).toBe(0);
 });}finally{streaming=false;}
},60000);
test('using a foreign sibling as the range cursor fails the same scalar and crossing check',async()=>{
 await refuses(leafAcceptance,s=>once(s,'while(node&&node!==parent.end&&!node._viewportEdge&&!node.dataset?.k)','while(false)'));
},60000);
