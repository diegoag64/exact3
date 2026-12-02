import {beforeAll,afterAll,test,expect} from 'bun:test';
import {mkdtempSync,rmSync,readFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';
let browser,server,temp,mode='development',scanSeed=false,indexSeed=false,staleSeed=false,observerSeed=false,activationGate,activationCode;
beforeAll(async()=>{
 temp=mkdtempSync(resolve(tmpdir(),'exact-omitted-'));
 const child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','omitted','publication_fixtures'],{env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_OMITTED_PUBLICATIONS:temp},stdout:'inherit',stderr:'inherit'});
 expect(await child.exited).toBe(0);
 server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:async request=>{
  if(new URL(request.url).pathname==='/activation.js'){await activationGate;return new Response(activationCode,{headers:{'content-type':'text/javascript'}})}
  const path=resolve(temp,mode,'.'+new URL(request.url).pathname.replace(/\/$/,'/index.html'));
  let body=readFileSync(path);
  if(activationGate&&!path.endsWith('.js')){
   const text=body.toString(),script=[...text.matchAll(/<script>([\s\S]*?)<\/script>/g)].at(-1);
   expect(script,'the published activation').toBeDefined();
   activationCode=script[1];body=text.replace(script[0],'<script src="/activation.js"></script>');
  }
  if(staleSeed&&!path.endsWith('.js')){const text=body.toString(),anchor='if(changed)hostIndex();';expect(text.split(anchor).length-1,'stale index seed anchor').toBe(1);body=text.replace(anchor,'if(changed){}');}
  if(indexSeed&&!path.endsWith('.js')){const text=body.toString(),anchor='if(changed)hostIndex();';expect(text.split(anchor).length-1,'index seed anchor').toBe(1);body=text.replace(anchor,'hostIndex();');}
  if(observerSeed&&!path.endsWith('.js')){
   const text=body.toString(),anchor='const nodes=hostMutations?hostNodes:';
   expect(text.split(anchor).length-1,'observer seed anchor').toBe(1);
   body=text.replace(anchor,"if(!hostMutations)throw Error('Style provenance requires MutationObserver');"+anchor);
  }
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
async function page(check,publication='development',ready,beforeLoad){
 mode=publication;const {targetId,sessionId}=await browser.page();const send=(m,p={})=>browser.cdp.send(m,p,sessionId);
 const e=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value};
 try{await send('Page.enable');if(beforeLoad)await send('Page.addScriptToEvaluateOnNewDocument',{source:beforeLoad});await send('Page.navigate',{url:server.url.href});await fixtureReady({evaluate:e},'omitted starter',ready??`!!document.querySelector('[data-testid]')${publication.includes('release')?'':"&&!!document.body.sessionHost"}`);return await check(e,send)}finally{await browser.cdp.send('Target.closeTarget',{targetId})}
}
function chain(trace){expect(trace[0].origin.kind,'omitted accent chain').toBe('omitted');expect(trace[0].origin.record.token).toBe('control.accent');expect(trace[0].origin.record.dial).toBe('accent');expect(trace[0].origin.default).toEqual({kind:'default',owner:'css'})}
test('an unused logical inset can be inspected on a development page',()=>page(async evaluate=>{
  for(const edge of ['inset_block_start','inset_block_end','inset_inline_start','inset_inline_end']){
    const trace=await evaluate(`document.body.sessionHost.styleTrace('starter-primary',${JSON.stringify(edge)})`);
    expect(trace[0].origin).toEqual({kind:'default',owner:'css'});
    expect(trace[0].value).toBe('auto');
  }
}));
test('web style explains the starters omitted accent',()=>page(async e=>{const t=await e(`document.body.sessionHost.styleTrace('starter-primary','text_color')`);chain(t);expect(t[0].origin).toEqual(JSON.parse(readFileSync(resolve(temp,'engine.json'),'utf8'))[0].origin);const seed=structuredClone(t);seed[0].origin=seed[0].origin.default;expect(()=>chain(seed)).toThrow('omitted accent chain')}));

function inherited(trace, color, line){
 expect(trace[0].origin.kind,'the ancestor supplies the colour').toBe('inherited');
 expect(trace[0].origin).toEqual({kind:'inherited',node:trace[1]?.node,property:'text_color'});
 expect(trace[1]?.origin.kind,'parent keeps its authored range').toBe('authored');
 expect(trace[1].origin.range).toMatchObject({file:'app.contract',line,col:14});
 expect(trace.map(row=>row.value)).toEqual([color,color]);
}
test('both readers resolve each coloured column, including the keyed row',()=>page(async e=>{
 const engine=JSON.parse(readFileSync(resolve(temp,'inherited.json'),'utf8'));
 const normalize=trace=>trace.map(({node,...row},i)=>({...row,node:i,origin:i===0?{...row.origin,node:1}:row.origin}));
 for(const [i,[id,color,line]] of [['child','#123456ff',4],['row','#765432ff',6]].entries()){
  const web=await e(`document.body.sessionHost.styleTrace('${id}','text_color')`);
  inherited(web,color,line);inherited(engine[i],color,line);
  expect(normalize(web)).toEqual(normalize(engine[i]));
  const seed=structuredClone(web);seed[0].origin={kind:'omitted',default:seed[0].origin};
  expect(()=>inherited(seed,color,line)).toThrow('the ancestor supplies the colour');
 }
},'inherited'));
for(const publication of ['inherited','inherited-release'])test(`${publication} presents each column's colour`,()=>page(async e=>{
 expect(await e(`['child','row'].map(id=>getComputedStyle(document.querySelector('[data-testid='+id+']')).color)`)).toEqual(['rgb(18, 52, 86)','rgb(118, 84, 50)']);
},publication));

function unusedIndexLaw(work){
 expect(work.index,'no index work without omission records').toBe(0);
 expect(work.mutations,'no mutation visits without omission records').toBe(0);
 expect(work.scans,'no site scans without a style query').toBe(0);
}
const countSiteScans=`globalThis.siteScans=0;
const queryAll=Element.prototype.querySelectorAll;
Element.prototype.querySelectorAll=function(selector){if(selector==='[data-site]')siteScans++;return queryAll.call(this,selector)};`;
const indexWork=`({index:document.body.sessionHost.styleIndexVisits?.()??0,mutations:document.body.sessionHost.styleMutationVisits?.()??0,scans:siteScans,ms:performance.now()})`;
for(const count of [8,64,512])test(`unused index retained=${count}`,()=>page(async(e,send)=>{
 const cold=await e(indexWork);
 for(const shown of [true,false]){
  const before=await e(indexWork);
  await click(e,send,'toggle');
  expect(await e(`!!document.querySelector('[data-testid=child]')`)).toBe(shown);
  const after=await e(indexWork),work={index:after.index-before.index,mutations:after.mutations-before.mutations,scans:after.scans-before.scans};
  console.info(`unused index retained=${count} shown=${shown} index=${work.index} records=${work.mutations} scans=${work.scans} ms=${after.ms-before.ms}`);
  unusedIndexLaw(work);
 }
 unusedIndexLaw(cold);
},`plain-${count}`,undefined,countSiteScans));
test('installing the unused index fails the zero work law on a real toggle',()=>page(async(e,send)=>{
 const index=readFileSync(new URL('../src/host-style-index.js',import.meta.url),'utf8');
 await e(`(()=>{const r=document.body;let commitView=()=>{};${index}})()`);
 const before=await e(indexWork);
 await click(e,send,'toggle');
 expect(await e(`!!document.querySelector('[data-testid=child]')`)).toBe(true);
 const after=await e(indexWork),work={index:after.index-before.index,mutations:after.mutations-before.mutations,scans:after.scans-before.scans};
 expect(work).toEqual({index:138,mutations:2,scans:1});
 expect(()=>unusedIndexLaw(work)).toThrow('no index work without omission records');
},'plain-64',undefined,countSiteScans));
for(const count of [8,64,512])test(`release toggle retained=${count}`,()=>page(async(e,send)=>{
 for(const shown of [true,false]){
  await click(e,send,'toggle');
  expect(await e(`!!document.querySelector('[data-testid=child]')`)).toBe(shown);
 }
},`plain-release-${count}`));

const withoutObserver='globalThis.MutationObserver=undefined';
test('a host without MutationObserver still reads style origins',()=>page(async(e,send)=>{
 expect(await e('typeof MutationObserver')).toBe('undefined');
 const read=()=>e(`document.body.sessionHost.styleTrace('primary','text_color')`);
 const cold=await read();chain(cold);
 expect(await e(`document.body.sessionHost.styleTrace('node ${cold[0].node}','text_color')`)).toEqual(cold);
 await click(e,send,'primary');
 expect(await e(`document.querySelector('[data-testid=count]').textContent`)).toBe('1');
 expect(await read()).toEqual(cold);
 await add(e);
 chain(await e(`document.body.sessionHost.styleTrace('added','text_color')`));
 expect(await e('document.body.sessionHost.styleIndexVisits()')).toBe(0);
},'live-nodes-8',undefined,withoutObserver));
test('requiring an observer refuses a mounted style read for its own reason',async()=>{
 observerSeed=true;
 try{await page(async e=>{
  expect(await e(`document.querySelector('[data-testid=primary]').textContent`)).toBe('Action');
  await expect(e(`document.body.sessionHost.styleTrace('primary','text_color')`)).rejects.toThrow('Style provenance requires MutationObserver');
 },'live-nodes-8',undefined,withoutObserver)}finally{observerSeed=false}
});
test('release colour still presents without MutationObserver',()=>page(async e=>{
 expect(await e(`getComputedStyle(document.querySelector('[data-testid=child]')).color`)).toBe('rgb(18, 52, 86)');
},'inherited-release',undefined,withoutObserver));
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
for(const publication of ['two-hop-release','when-release'])test(`${publication} presents the default button`,()=>page(async e=>{
 const values=await e(`(()=>{const n=document.querySelector('[data-testid=primary]'),probe=document.createElement('button');n.after(probe);return [n.textContent,getComputedStyle(n).color,getComputedStyle(probe).color]})()`);
 expect(values).toEqual(['Action',values[2],values[2]]);
},publication));
test('web computed mix over a literal dial keeps its emitted token',()=>page(async e=>{expect(await e(`typeof document.body.sessionHost.styleIndexVisits`)).toBe('undefined');const trace=await e(`document.body.sessionHost.styleTrace('primary','text_color')`);expect(trace[0].origin.kind).toBe('token');expect(trace[0].origin.name).toBe('control.accent')},'computed-literal'));

test('a shared style retains its omitted binding in the browser',()=>page(async e=>{
 const trace=await e(`document.body.sessionHost.styleTrace('primary','text_color')`);
 chain(trace);
 expect(trace[0].origin.record.applying).toMatchObject({file:'app.contract',line:2,col:3});
},'shared-style'));
test('an omitted two-hop shared style refuses only where it applies',()=>page(async e=>{
 await expect(e(`document.body.sessionHost.styleTrace('primary','text_color')`)).rejects.toThrow('dial-provenance.chain');
 const [override]=await e(`document.body.sessionHost.styleTrace('override','text_color')`);
 expect(override.origin.kind).toBe('authored');
},'shared-style-two-hop'));
for(const publication of ['shared-style','shared-style-release'])test(`${publication} presents the default and overriding colours`,()=>page(async e=>{
 const colors=await e(`(()=>{const primary=document.querySelector('[data-testid=primary]');return [primary,primary.parentElement,document.querySelector('[data-testid=override]')].map(n=>getComputedStyle(n).color)})()`);
 expect(colors).toEqual([colors[1],colors[1],'rgb(118, 84, 50)']);
},publication));

test('a dropped hover row keeps its applying range',()=>page(async e=>{
 const trace=await e(`document.body.sessionHost.styleTrace('primary','text_color')`);
 chain(trace);
 expect(trace[0].origin.record.applying).toMatchObject({file:'app.contract',line:5,col:9});
},'state-look'));
test('a dropped two-hop hover row refuses by name',()=>page(async e=>{
 await expect(e(`document.body.sessionHost.styleTrace('primary','text_color')`)).rejects.toThrow('dial-provenance.chain');
},'state-look-two-hop'));
for(const publication of ['state-look','state-look-release'])test(`${publication} keeps the default through real hover`,()=>page(async(e,send)=>{
 const read=()=>e(`getComputedStyle(document.querySelector('[data-testid=primary]')).color`);
 const cold=await read();
 const [x,y]=await e(`(()=>{const r=document.querySelector('[data-testid=primary]').getBoundingClientRect();return [r.x+r.width/2,r.y+r.height/2]})()`);
 await send('Input.dispatchMouseEvent',{type:'mouseMoved',x,y});
 expect(await e(`document.querySelector('[data-testid=primary]').matches(':hover')`)).toBe(true);
 expect(await read()).toBe(cold);
},publication));

test('a duplicate package token keeps the app alias and dial ranges',()=>page(async e=>{
 const trace=await e(`document.body.sessionHost.styleTrace('primary','text_color')`);
 chain(trace);
 expect(trace[0].origin.record.alias.file).toBe('app.forma');
 expect(trace[0].origin.record.declaration.file).toBe('app.forma');
},'app-token'));
for(const publication of ['app-token','app-token-release'])test(`${publication} presents the default colour chosen by the app token`,()=>page(async e=>{
 const colors=await e(`(()=>{const n=document.querySelector('[data-testid=primary]');return [n,n.parentElement].map(e=>getComputedStyle(e).color)})()`);
 expect(colors[0]).toBe(colors[1]);
 expect(colors[0]).not.toBe('rgb(171, 205, 239)');
},publication));
test('release computed literal publishes the mix',()=>page(async e=>{
 const [actual,expected]=await e(`(()=>{const n=document.querySelector('[data-testid=primary]'),probe=document.createElement('button');probe.style.color='color-mix(in srgb, #245f93 60%, white)';n.after(probe);return [n,probe].map(e=>getComputedStyle(e).color)})()`);
 expect(actual).toBe(expected);
},'computed-literal-release'));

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
test('styleTrace skips explicit CSS clears on self and ancestors in parity with engine',()=>page(async e=>{
 const engine=JSON.parse(readFileSync(resolve(temp,'explicit-clears.json'),'utf8'));
 const normalize=(trace,prop)=>trace.map(({node,value,...row},i)=>({...row,node:i,value:value==='CanvasText'?'#000000ff':prop==='font_size'?value.replace(/px$/,''):value,origin:row.origin.kind==='inherited'?{...row.origin,node:i+1}:row.origin}));
 for(const [id,prop] of [
  ['mid-inherit','text_color'],['leaf-inherit','text_color'],
  ['mid-inherit','font_size'],['leaf-inherit','font_size'],
  ['mid-unset','text_color'],['leaf-unset','text_color'],
  ['mid-current','text_color'],['leaf-current','text_color'],
  ['bare-inherit','text_color'],['bare-leaf','text_color'],
 ]){
  const web=await e(`document.body.sessionHost.styleTrace(${JSON.stringify(id)},${JSON.stringify(prop)})`);
  const want=engine[`${id}:${prop}`];
  expect(normalize(web,prop),`${id}:${prop}`).toEqual(normalize(want,prop));
 }
},'explicit-clears'));
