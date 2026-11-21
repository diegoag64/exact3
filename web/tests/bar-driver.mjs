// Contributor-only measurement of LLP 1172.011; no code here ships with an app.
import {readFileSync, writeFileSync, readdirSync, mkdirSync, mkdtempSync, rmSync} from 'node:fs';
import {resolve, relative} from 'node:path';
import {createHash} from 'node:crypto';
import {brotliCompressSync, constants} from 'node:zlib';
import {cpus} from 'node:os';
import {execFileSync} from 'node:child_process';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {documentFor} from './routes-publication.mjs';
import {barPath, inputKinds, loadMetrics, readBar, readingsPath, recordLab, selectLabHost, timingFailures} from './bar-readings.mjs';
export {timingFailures} from './bar-readings.mjs';

const root=resolve(import.meta.dir,'../..');
const compress=b=>b.length ? brotliCompressSync(b,{params:{[constants.BROTLI_PARAM_QUALITY]:11,[constants.BROTLI_PARAM_LGWIN]:22}}).length : 0;
export function measureBytes(files, names) {
  let raw=0,brotli=0,script=0,script_brotli=0;
  for(const name of new Set(names)) {
    const bytes=files.get(name);if(!bytes)throw Error(`Missing delivered file ${name}`);
    raw+=bytes.length;brotli+=compress(bytes);
    const scripts=name.endsWith('.html') ? [...bytes.toString().matchAll(/<script\b[^>]*>([\s\S]*?)<\/script\s*>/gi)].map(m=>Buffer.from(m[1])) : /\.(m?js)$/.test(name) ? [bytes] : [];
    for(const body of scripts){script+=body.length;script_brotli+=compress(body);}
  }
  return {raw,brotli,script,script_brotli};
}
export function closureFiles(files,document,entryURL,observed=[]) {
  const found=new Set(),origin=new URL(entryURL).origin;
  const visit=(name,url)=>{
    if(found.has(name))return;found.add(name);
    const bytes=files.get(name);if(!bytes)throw Error(`Missing prepared closure file ${name}; publish it beside its entry`);
    const text=bytes.toString(),refs=[];
    const scripts=code=>refs.push(...new Bun.Transpiler({loader:'js'}).scanImports(code).map(i=>i.path));
    const css=code=>{for(const m of code.matchAll(/(?:@import\s*|url\(\s*)["']([^"']+)["']/g))refs.push(m[1]);};
    if(name.endsWith('.html')){
      for(const m of text.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script\s*>/gi)){
        const src=m[1].match(/\bsrc=["']([^"']+)["']/i);if(src)refs.push(src[1]);else if(!/type=["']application\/(?:ld\+)?json/.test(m[1]))scripts(m[2]);
      }
      for(const m of text.matchAll(/<link\b([^>]*)>/gi))if(/\brel=["'](?:stylesheet|preload|modulepreload)["']/i.test(m[1])){const href=m[1].match(/\bhref=["']([^"']+)["']/i);if(href)refs.push(href[1]);}
      for(const m of text.matchAll(/<style\b[^>]*>([\s\S]*?)<\/style>/gi))css(m[1]);
    }else if(/\.m?js$/.test(name))scripts(text);
    else if(name.endsWith('.css'))css(text);
    for(const ref of refs){if(ref.startsWith('data:'))continue;const resolved=new URL(ref,url);if(resolved.origin!==origin)throw Error(`Outside prepared closure: ${resolved.origin}`);visit(decodeURIComponent(resolved.pathname.slice(1)),resolved);}
  };
  visit(document,new URL(entryURL));
  for(const name of observed)visit(name,new URL('/'+name,entryURL));
  return [...found];
}
export function codeRequestsFail(requests) {
  const seen = new Set();
  return requests.filter(row => row.bytes > 0 && !row.failed && row.status >= 200 && row.status < 300).flatMap(row => {
    const url = new URL(row.url).pathname;
    const key = row.document + ' ' + url;
    if (seen.has(key)) return [`route code transferred twice: ${url}`];
    seen.add(key);
    return [];
  });
}
export function routeCodeRequests(events) {
  const rows = new Map();
  for (const {method, params} of events) {
    if (method === 'Network.responseReceived' && new URL(params.response.url).pathname.startsWith('/regions/')) {
      rows.set(params.requestId, {url:params.response.url, document:params.loaderId,
        status:params.response.status, bytes:0, cached:false, failed:false});
    } else if (method === 'Network.dataReceived') {
      const row = rows.get(params.requestId);
      // A late consumer of a cache fill can have its own response and no cache flag.
      if (row) row.bytes += params.encodedDataLength;
    } else if (method === 'Network.loadingFailed') {
      const row = rows.get(params.requestId);
      if (row) row.failed = true;
    }
  }
  for (const row of rows.values()) row.cached = row.bytes === 0 && !row.failed && row.status === 200;
  return [...rows.values()];
}
export function codeBytes(files,regions) {
  return Object.entries({'@continuation':regions.continuation,...regions.templates}).map(([name,path])=>({name,path,...measureBytes(files,[path.replace(/^\//,'')])}));
}
export function checkReading(reading, limits) {
  return ['raw','brotli','script','script_brotli'].flatMap(key=> !Number.isFinite(limits?.[key]) ? [`${key} missing ceiling`] : reading[key]>limits[key] ? [`${key} exceeds ceiling`] : []);
}
function byteFailures(label,value,cap) {
  return checkReading(value,cap).map(f=>{const key=f.split(' ')[0];return `${label}: ${f}; ${value[key]} / ${cap?.[key]??'missing'}; reduce the delivered closure to its recorded ceiling`;});
}
export function summarize(values) {
  if(!values.length||values.some(n=>!Number.isFinite(n)))throw Error('missing finite reading');
  const v=[...values].sort((a,b)=>a-b);return {median:v[Math.floor(v.length/2)],min:v[0],max:v.at(-1),spread:v.at(-1)-v[0]};
}
export function nominalInputFindings(row, macTarget) {
  if (row.profile !== 'mac') return [];
  return inputKinds.filter(kind => row[kind]?.median > macTarget)
    .map(kind => `${row.route}/${row.profile}/${kind}: INP ${row[kind].median} > ${macTarget}`);
}
export function validateCoverage(bar, profiles, readings) {
  const failures=[];
  for(const route of bar.route)for(const profile of profiles){
    const row=readings.find(r=>r.route===route.name&&r.profile===profile), label=`${route.name}/${profile}`;
    if(!row){failures.push(`${label}: missing reading`);continue;}
    if(row.samples.length!==bar.measures.lcp.samples)failures.push(`${label}: expected ${bar.measures.lcp.samples} samples`);
    for(const s of row.samples){
      if(!Number.isFinite(s.lcp)||s.lcp<=0||!Number.isFinite(s.cls))failures.push(`${label}: missing vitals`);
      if(route.measures.includes('inp'))for(const kind of inputKinds){
        const i=s.interactions?.find(i=>i.kind===kind);
        if(!i?.outcome)failures.push(`${label}/${kind}: missing presented outcome`);
        if(!i?.event_count||!Number.isFinite(i.duration))failures.push(`${label}/${kind}: missing Event Timing`);
      }
      failures.push(...codeRequestsFail(s.code_requests??[]).map(f=>`${label}: ${f}`));
    }
  }
  return [...new Set(failures)];
}
function filesIn(dir) {
  const files=new Map();
  function visit(at){for(const e of readdirSync(at,{withFileTypes:true})){const p=resolve(at,e.name);if(e.isDirectory())visit(p);else if(!p.endsWith('/reading.json'))files.set(relative(dir,p),readFileSync(p));}}
  visit(dir);return files;
}
function machine() {
  if(process.platform==='darwin'){
    const version=execFileSync('sw_vers',['-productVersion'],{encoding:'utf8'}).trim();
    const model=execFileSync('sysctl',['-n','hw.model'],{encoding:'utf8'}).trim();
    return {os:`macOS ${version}`,hardware:`${model}; ${cpus()[0].model}`,profile:'mac'};
  }
  if(process.platform!=='linux')throw Error('Run the bar on a recorded Linux host or on a Mac');
  const os=readFileSync('/etc/os-release','utf8').match(/^PRETTY_NAME="([^"]+)"/m)?.[1];
  const model=readFileSync('/sys/devices/virtual/dmi/id/product_name','utf8').trim();
  const cpu=cpus()[0].model,profile='linux_'+(cpu.match(/EPYC (\w+)/)?.[1]?'epyc_'+cpu.match(/EPYC (\w+)/)[1]:cpu.replace(/[^a-z0-9]+/gi,'_').toLowerCase());
  return {os,hardware:`${model}; ${cpu}`,profile};
}
const observation=`
self.bar={id:crypto.randomUUID(),lcp:0,cls:0,shifts:[],events:[],errors:[],pageshows:[],effects:[]};
addEventListener('error',e=>bar.errors.push(e.message));
addEventListener('pageshow',e=>bar.pageshows.push({persisted:e.persisted,time:performance.now()}));
new PerformanceObserver(l=>{for(const e of l.getEntries())bar.lcp=e.startTime}).observe({type:'largest-contentful-paint',buffered:true});
new PerformanceObserver(l=>{for(const e of l.getEntries())if(!e.hadRecentInput){bar.cls+=e.value;bar.shifts.push({...e.toJSON(),sources:e.sources.map(s=>({node:s.node?.outerHTML.slice(0,300),previous:s.previousRect.toJSON(),current:s.currentRect.toJSON()}))})}}).observe({type:'layout-shift',buffered:true});
for(const type of ['event','first-input'])new PerformanceObserver(l=>{for(const e of l.getEntries())bar.events.push({...e.toJSON(),target:e.target?.getAttribute('data-testid'),kind:type})}).observe({type,buffered:true,durationThreshold:16});
`;
const pause=ms=>new Promise(r=>setTimeout(r,ms));
export async function until(p,expression,ms=10000){const end=Date.now()+ms;do{try{if(await p.evaluate(expression))return;}catch(e){if(!/context|navigat/i.test(e.message))throw e;}await pause(10);}while(Date.now()<end);throw Error(`Deadline: ${expression}; ${JSON.stringify(await p.evaluate("({url:location.href,body:document.body?.innerText.slice(0,800),errors:self.bar?.errors})"))}`);}
export const selector=id=>`document.querySelector(${JSON.stringify(`[data-testid="${id}"]`)})`;
export async function frames(p){await p.evaluate('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))');}
export async function pageFor(profile, {observe=true, attached, read}={}) {
  if (attached) {
    const {withAttachedPage}=await import('./bar-attached.mjs');
    return withAttachedPage(attached,profile,observe?observation:'',read);
  }
  const browser=await cdpBrowser({needs:['perf','bfcache']});
  const {targetId,sessionId}=await browser.page();const events=[];
  const listener=m=>{if(m.sessionId===sessionId)events.push(m);};browser.cdp.listeners.push(listener);
  const call=(m,args={})=>browser.cdp.send(m,args,sessionId);
  const p={events,call,browser,sessionId,async evaluate(expression){const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(r.exceptionDetails.text+': '+r.exceptionDetails.exception?.description);return r.result.value;},async close(){browser.cdp.listeners.splice(browser.cdp.listeners.indexOf(listener),1);await browser.cdp.send('Target.closeTarget',{targetId});await browser.close();}};
  await call('Page.enable');await call('Network.enable');await call('Performance.enable');
  await call('Emulation.setCPUThrottlingRate',{rate:profile.cpu_slowdown});
  if(profile.rtt_ms)await call('Network.emulateNetworkConditions',{offline:false,latency:profile.rtt_ms,downloadThroughput:profile.down_kbps*1000/8,uploadThroughput:profile.up_kbps*1000/8,connectionType:'cellular3g'});
  await call('Emulation.setDeviceMetricsOverride',{width:profile.rtt_ms?390:1280,height:profile.rtt_ms?844:900,deviceScaleFactor:1,mobile:!!profile.rtt_ms});
  if(observe)await call('Page.addScriptToEvaluateOnNewDocument',{source:observation});
  return p;
}
export async function navigate(p,url,ready){const old=await p.evaluate('self.bar?.id??null');await p.call('Page.navigate',{url});await until(p,`self.bar?.id!==${JSON.stringify(old)}&&document.readyState==='complete'&&${ready?`!!${selector(ready)}`:'true'}`);await p.evaluate('Promise.all([...document.images].filter(i=>i.loading!=="lazy"||i.getBoundingClientRect().top<innerHeight).map(i=>i.decode()))');await frames(p);await pause(100);}
// CDP input uses the visual viewport; DOM rectangles use the layout viewport.
export function inputPoint(b,v) {
  return {x:(Math.max(v.offsetLeft,b.left)+Math.min(v.offsetLeft+v.width,b.right))/2-v.offsetLeft,y:(Math.max(v.offsetTop,b.top)+Math.min(v.offsetTop+v.height,b.bottom))/2-v.offsetTop};
}
export async function input(p,id,keyboard,typeValue) {
  const expression=selector(id);
  await p.evaluate(`if(!${expression})throw Error('Missing bar input '+${JSON.stringify(id)}+' at '+location.href);${expression}.scrollIntoView({block:'center',inline:'nearest'});${expression}.focus();true`);
  await frames(p);
  const box=await p.evaluate(`(${inputPoint.toString()})(${expression}.getBoundingClientRect(),visualViewport)`);
  if(typeValue!==undefined){
    if(!keyboard)for(const type of ['mousePressed','mouseReleased'])await p.call('Input.dispatchMouseEvent',{type,button:'left',clickCount:1,...box});
    const select={key:'a',code:'KeyA',windowsVirtualKeyCode:65};
    await p.call('Input.dispatchKeyEvent',{...select,type:'rawKeyDown',commands:['selectAll']});
    await p.call('Input.dispatchKeyEvent',{...select,type:'keyUp'});
    for(const ch of typeValue){await p.call('Input.dispatchKeyEvent',{type:'keyDown',key:ch,text:ch});await p.call('Input.dispatchKeyEvent',{type:'keyUp',key:ch});}
  }else if(keyboard){
    await p.call('Input.dispatchKeyEvent',{type:'keyDown',key:'Enter',code:'Enter',windowsVirtualKeyCode:13,text:'\r'});
    await p.call('Input.dispatchKeyEvent',{type:'keyUp',key:'Enter',code:'Enter',windowsVirtualKeyCode:13});
  }else{
    await p.call('Input.dispatchMouseEvent',{type:'mousePressed',button:'left',clickCount:1,...box});
    await p.call('Input.dispatchMouseEvent',{type:'mouseReleased',button:'left',clickCount:1,...box});
  }
}
export async function presented(p,step,expected) {
  const e=selector(step.outcome??step.target);
  await until(p, `(${expected??`!!${e}`})&&!!${e}?.getClientRects().length&&getComputedStyle(${e}).visibility!=='hidden'`);await frames(p);
  return p.evaluate(`({time:performance.now(),text:${e}?.textContent,value:${e}?.value})`);
}
export function outcomeFor(route,iteration) {
  if(route.name==='counter')return `${selector('counter-value')}?.textContent===${JSON.stringify(String(iteration+1))}`;
  if(route.name==='product')return `${selector('cart-value')}?.textContent===${JSON.stringify(`${iteration+1} ${iteration?'objects':'object'} in your cart`)}`;
  if(route.name==='live')return `${selector('live-mark-state')}?.textContent===${JSON.stringify(iteration?'Unmarked':'Marked')}`;
  if(route.name==='products')return `location.search===${JSON.stringify(iteration?'?category=light':'?category=storage')}`;
  return `${selector('reply-address')}?.value===${JSON.stringify(iteration?'parcel@example.invalid':'unfinished')}`;
}
async function interaction(p,route,keyboard,warm) {
  const step=route.interaction.find(s=>s.measure==='inp');
  if(route.name==='live'&&!warm)await until(p,`!!${selector('live-item-0')}`,3000);
  const target=route.name==='products'&&warm?'filter-light':step.target;
  const finish=await traceStart(p);
  const frame=(await p.call('Page.getFrameTree')).frameTree.frame.id;
  const before=await p.evaluate('({time:performance.now(),count:bar.events.length})');
  let trace;try {
  await input(p,target,keyboard,step.op==='type'?(warm?'parcel@example.invalid':'unfinished'):undefined);
  const outcome=await presented(p,step,outcomeFor(route,warm?1:0));
  await pause(160);
  trace=await finish();
  const events=inputTimings(trace,frame,before.time);
  const duration=events.length?Math.max(...events.map(e=>e.duration)):null;
  return {kind:`${keyboard?'keyboard':'pointer'}-${warm?'warm':'cold'}`,duration,event_count:events.length,outcome:!!outcome,presented_ms:outcome.time-before.time,events};
  }finally{if(!trace)await finish();}
}
export async function inputPair(route, profile, base, keyboard, after = () => undefined) {
  // A fresh document per cold modality; inline activation shares document delivery.
  const active = await pageFor(profile);
  try {
    await active.call('Network.setExtraHTTPHeaders', { headers: { 'X-Bar-Code-Delay': '200' } });
    await navigate(active, new URL(route.entry_url, base).href, route.ready);
    const cold = await interaction(active, route, keyboard, false);
    const warm = await interaction(active, route, keyboard, true);
    return { interactions: [cold, warm], after: await after(active) };
  } finally { await active.close(); }
}
export function inputTimings(trace,frame,since) {
  return trace.filter(e=>e.name==='EventTiming'&&e.ph==='b').map(e=>e.args?.data).filter(e=>e?.frame===frame&&e.interactionId>0&&e.timeStamp>=since&&Number.isFinite(e.duration));
}
export async function traceStart(p, extraCategories=[]){
  const trace=[];const listen=m=>{if(m.method==='Tracing.dataCollected')trace.push(...m.params.value);};
  p.browser.cdp.listeners.push(listen);
  await p.browser.cdp.send('Tracing.start',{categories:['devtools.timeline','v8','disabled-by-default-devtools.timeline',...extraCategories].join(','),transferMode:'ReportEvents'});
  return async()=>{let done;const completed=new Promise(r=>done=r),end=m=>{if(m.method==='Tracing.tracingComplete')done();};p.browser.cdp.listeners.push(end);
    await p.browser.cdp.send('Tracing.end');await completed;
    p.browser.cdp.listeners.splice(p.browser.cdp.listeners.indexOf(listen),1);p.browser.cdp.listeners.splice(p.browser.cdp.listeners.indexOf(end),1);
    return trace;};
}
export function traceTimes(trace) {
  // Top-level compile and evaluation slices are reported separately, never summed into total main-thread time.
  const total=name=>trace.filter(e=>name.test(e.name)&&e.ph==='X'&&e.args?.data?.url?.startsWith('http://127.0.0.1:')).reduce((n,e)=>n+(e.dur??0)/1000,0);
  return {parse_ms:total(/^(v8\.compile|V8\.CompileScript|V8\.CompileCode)$/),evaluation_ms:total(/^(EvaluateScript|EvaluateModule)$/)};
}
export function cacheAccepted(timing,networkRequests) {
  return timing.transfer===0&&timing.encoded>0&&networkRequests===0;
}
export function repeatFailures(reading) {
  const failures=[];
  if(!reading?.second?.cache)failures.push('second visit did not paint without a network request');
  if(!reading?.back)failures.push('missing bfcache reading');
  else if(reading.back.exact_owned_reasons?.length)failures.push('Exact-owned bfcache blocker');
  else if(!reading.back.restored&&!reading.back.cdp_reasons?.length)failures.push('missing bfcache refusal reason');
  return failures;
}
export async function repeat(p,route,base,requestCount) {
  await navigate(p,new URL(route.entry_url,base).href,route.ready);
  const marker=await p.evaluate('self.barDocument=crypto.randomUUID()');
  await navigate(p,new URL(route.away_url,base).href,route.away_ready);
  await p.evaluate('history.back()');await until(p,`location.pathname===${JSON.stringify(route.entry_url.split('?')[0])}&&!!${selector(route.ready)}`);
  await frames(p);
  const back=await p.evaluate(`({restored:self.barDocument===${JSON.stringify(marker)},persisted:bar.pageshows.at(-1)?.persisted,reasons:performance.getEntriesByType('navigation')[0]?.notRestoredReasons?.toJSON()??null})`);
  const event=p.events.findLast(e=>e.method==='Page.backForwardCacheNotUsed');
  if(event)back.cdp_reasons=event.params.notRestoredExplanations;
  back.exact_owned_reasons=(back.cdp_reasons??[]).filter(r=>!['HTTPStatusNotOK','BrowsingInstanceNotSwapped'].includes(r.reason));
  p.events.length=0;
  const beforeSecond=requestCount();
  await navigate(p,new URL(route.entry_url,base).href,route.ready);
  const timing=await p.evaluate(`(()=>{const n=performance.getEntriesByType('navigation')[0];return {transfer:n.transferSize,encoded:n.encodedBodySize,request_ms:n.responseStart-n.requestStart,load_ms:n.loadEventEnd,paint:performance.getEntriesByType('paint').map(e=>e.toJSON())}})()`);
  const response=p.events.find(e=>e.method==='Network.responseReceived'&&e.params.type==='Document')?.params.response;
  const network_requests=requestCount()-beforeSecond;
  return {back,second:{...timing,network_requests,from_disk_cache:response?.fromDiskCache??false,cache:cacheAccepted(timing,network_requests)}};
}
function predicate(step) {
  const text=step.predicate??'visible',el=selector(step.target),conditions=[`!!${el}`,`!!${el}.getClientRects().length`,`getComputedStyle(${el}).visibility!=='hidden'`];
  if(text.startsWith('text='))conditions.push(`${el}.textContent===${JSON.stringify(text.slice(5).split(';')[0])}`);
  if(text.includes('URL='))conditions.push(`location.pathname+location.search+location.hash===${JSON.stringify(text.split('URL=')[1].split(';')[0])}`);
  if(text.includes('href='))conditions.push(`${el}.getAttribute('href')===${JSON.stringify(text.split('href=')[1].split(';')[0])}`);
  if(text.includes('role='))conditions.push(`${el}.getAttribute('role')===${JSON.stringify(text.split('role=')[1].split(/[ ;]/)[0])}`);
  if(text.includes('in viewport'))conditions.push(`${el}.getBoundingClientRect().top>=0&&${el}.getBoundingClientRect().top<innerHeight`);
  if(text.includes('image decoded'))conditions.push(`${el}.complete&&${el}.naturalWidth>0`);
  if(text.includes('before live-item-4'))conditions.push(`!${selector('live-item-4')}`);
  for(const kind of ['contains','excludes'])if(text.includes(kind+' '))for(const part of text.split(kind+' ')[1].split(';')[0].split(' and '))conditions.push(`${kind==='excludes'?'!':''}${el}.textContent.includes(${JSON.stringify(part)})`);
  return conditions.join('&&');
}
const driverSteps = new Map([
  ['navigate', (p, step, base) => navigate(p, new URL(step.url, base).href)],
  ['back', p => p.evaluate('history.back();true')],
  ['forward', p => p.evaluate('history.forward();true')],
  ['reload', async p => navigate(p, await p.evaluate('location.href'))],
  ['tap', (p, step) => input(p, step.target, false)],
  ['type', (p, step) => input(p, step.target, false, step.value)],
  ['wait-for', async (p, step, _base, route) => {
    await until(p, predicate(step), step.timeout_ms);
    if (step.predicate.includes('HTTP 404')) {
      const status = await p.evaluate("performance.getEntriesByType('navigation')[0].responseStatus");
      if (status !== 404) throw Error(`Expected HTTP 404, received ${status}`);
    }
    if (step.predicate.includes('five rows in declared order')) {
      const rows = await p.evaluate("[...document.querySelectorAll('[data-testid^=live-item-]')].map(e=>e.textContent)");
      if (JSON.stringify(rows) !== JSON.stringify(route.feed.messages)) throw Error('Feed order differs from the workload');
    }
  }],
]);
export const driverVerbs = Object.freeze([...driverSteps.keys()]);

async function declaredLeg(p, route, base) {
  let checks = 0;
  for (const step of route.interaction) {
    const drive = driverSteps.get(step.op);
    if (!drive) throw Error(`Unknown bar operation ${step.op}`);
    await drive(p, step, base, route);
    if (step.op === 'wait-for') checks++;
  }
  return checks;
}
async function runSample(route,profile,base,tracePath) {
  const p=await pageFor(profile);let finish;
  try{
    finish=await traceStart(p);
    await navigate(p,new URL(route.entry_url,base).href,route.ready);
    if(route.name==='live')await until(p,`!!${selector('live-item-4')}`,7000);
    const sample=await p.evaluate('({lcp:bar.lcp,cls:bar.cls,shifts:bar.shifts,errors:bar.errors,navigation:performance.getEntriesByType(\"navigation\")[0].toJSON()})');
    const resources=p.events.filter(e=>e.method==='Network.responseReceived').map(e=>({url:e.params.response.url,type:e.params.type,status:e.params.response.status}));
    const trace=await finish();finish=null;Object.assign(sample,traceTimes(trace));
    writeFileSync(tracePath,JSON.stringify(trace));
    sample.resources=resources;
    sample.interactions=[];
    sample.declared_checks=await declaredLeg(p,route,base);
    sample.code_requests = routeCodeRequests(p.events);

    if(route.measures.includes('inp'))for(const keyboard of [false,true]){
      const { interactions } = await inputPair(route, profile, base, keyboard);
      sample.interactions.push(...interactions);
    }
    return sample;
  }finally{if(finish)await finish();await p.close();}
}
export async function publicationBytes(files,table,base,limits) {
  const documents=[],failures=[],p=await pageFor({cpu_slowdown:1});
  try {
    const urls=new Map();for(const row of table)if(!row.redirect&&!urls.has(row.document))urls.set(row.document,row.sample_url??row.url??(row.notfound?'/absent':row.pattern.replace(/:[^/]+/g,'unpublished')));
    for(const [document,url] of urls){try{
      p.events.length=0;await navigate(p,new URL(url,base).href);
      const names=[document,...p.events.filter(e=>e.method==='Network.responseReceived').map(e=>e.params.response.url).filter(u=>new URL(u).pathname!=='/favicon.ico').map(u=>{const parsed=new URL(u);if(parsed.origin!==base.origin)throw Error(`Outside closure: ${parsed.origin}`);return files.has(parsed.pathname.slice(1))?parsed.pathname.slice(1):documentFor(table,parsed.pathname+parsed.search).document;})];
      const closure=closureFiles(files,document,new URL(url,base).href,names);
      const value={document,url,files:closure,...measureBytes(files,closure)};documents.push(value);
      const cap=limits.fixture_root_routes[document];failures.push(...byteFailures(document,value,{raw:cap?.closure_raw,brotli:cap?.closure_brotli,script:cap?.script,script_brotli:cap?.script_brotli}));
      const original=files.get(document);files.set(document,Buffer.concat([original,Buffer.from(' ')]));
      const refused=checkReading(measureBytes(files,closure),value);files.set(document,original);
      if(!refused.includes('raw exceeds ceiling'))failures.push(`${document}: one-byte seed was accepted`);
    }catch(error){failures.push(`${document}: ${error.message}`);}}
  }finally{await p.close();}
  for(const name of files.keys())if(name.endsWith('.html')&&!documents.some(d=>d.document===name))failures.push(`${name}: published document has no reading`);
  const app=measureBytes(files,[...documents.flatMap(d=>d.files),...[...files.keys()].filter(n=>n.endsWith('.js'))]);
  failures.push(...byteFailures('app closure',app,limits.fixture_root_app));
  return {documents,app,failures};
}
async function remeasureRepeat(row,profile,route,server,requests,result) {
  row.repeats=[];
  for(let i=0;i<result.samples_per_route_profile;i++){
    const p=await pageFor(profile);
    try{
      result.browser??=(await p.browser.cdp.send('Browser.getVersion')).product;
      const reading=await repeat(p,route,server.url,()=>requests.filter(u=>u===route.entry_url).length);
      row.repeats.push(reading);
      result.failures.push(...repeatFailures(reading).map(f=>`${route.name}/${row.profile}/repeat/${i}: ${f}`));
    }catch(e){result.failures.push(`${route.name}/${row.profile}/repeat/${i}: ${e.message}`);}
    finally{await p.close();}
  }
  row.repeat=row.repeats[0];
}
export function servePublication(site, port=0) {
  const files=filesIn(site),table=JSON.parse(files.get('routes.json'));
  const requests=[];
  const server=Bun.serve({port,hostname:'127.0.0.1',fetch(req){
    const url=new URL(req.url);requests.push(url.pathname+url.search);if(url.pathname==='/favicon.ico')return new Response(null,{status:204});
    const row=files.has(url.pathname.slice(1))?{document:url.pathname.slice(1)}:documentFor(table,url.pathname+url.search);
    const bytes=files.get(row.document);if(!bytes)return new Response('Missing publication file',{status:500});
    const type=row.document.endsWith('.svg')?'image/svg+xml':row.document.endsWith('.html')?'text/html; charset=utf-8':row.document.endsWith('.js')?'application/javascript':row.document.endsWith('.css')?'text/css':row.document.endsWith('.json')?'application/json':row.document.endsWith('.wasm')?'application/wasm':row.document.endsWith('.png')?'image/png':'application/octet-stream';
    const headers={'content-type':type,'cache-control':'public, max-age=3600',etag:'"'+createHash('sha256').update(bytes).digest('hex')+'"'};
    const delay=Number(req.headers.get('X-Bar-Code-Delay')??0),offset=bytes.indexOf('<script');
    if(delay&&offset>=0)return new Response(new ReadableStream({async start(c){c.enqueue(bytes.subarray(0,offset));await pause(delay);c.enqueue(bytes.subarray(offset));c.close();}}),{status:row.status??200,headers});
    return new Response(bytes,{status:row.status??200,headers});
  }});
  return {files,table,requests,server};
}
export async function run({site=resolve(root,'target/wbar-site'),record=false,firstRecord=false,only,profile:requested,bytesOnly=false,repeatOnly=false,journeysOnly=false,output=resolve(root,'target/wbar-reading.json')}={}) {
  if (firstRecord && !record) throw Error('Use --first-record with --record');
  if (record && (only || requested || bytesOnly || repeatOnly || journeysOnly)) {
    throw Error('Run the full bar on both lab profiles to use --record');
  }
  if ([barPath, readingsPath].includes(resolve(output))) throw Error('Pass a separate JSON receipt path');
  const bar=readBar();
  const limits=Object.assign({},...readdirSync(resolve(root,'web/ratchets')).sort().map(name=>Bun.TOML.parse(readFileSync(resolve(root,'web/ratchets',name),'utf8'))));
  const host=machine();
  const profiles={[host.profile]:host.profile==='mac'?bar.profiles.mac:{cpu_slowdown:1},mobile_lab:bar.profiles.mobile_lab};
  if(requested&&!Object.hasOwn(profiles,requested)){
    if(requested==='mac')throw Error('Run --profile mac on a Mac to take the hardware reading');
    throw Error(`Unknown profile ${requested}; choose ${Object.keys(profiles).join(' or ')}`);
  }
  const selected=requested?{[requested]:profiles[requested]}:profiles;
  const retained=bytesOnly?undefined:selectLabHost(readBar(readingsPath),host,{firstRecord});
  const {files,table,requests,server}=servePublication(site);
  const build_digest=createHash('sha256');for(const [name,bytes] of [...files].sort(([a],[b])=>a.localeCompare(b))){build_digest.update(name);build_digest.update('\0');build_digest.update(bytes);}
  const result={date:new Date().toISOString(),...host,browser:null,samples_per_route_profile:bar.measures.lcp.samples,file_sizes:Object.fromEntries([...files].map(([name,b])=>[name,{raw:b.length,brotli:compress(b)}])),build_digest:build_digest.digest('hex'),bytes:[],readings:[],failures:[],findings:[]};
  const traceDir=resolve(root,'target/wbar-traces');mkdirSync(traceDir,{recursive:true});
  try{
    const receipt=JSON.parse(readFileSync(resolve(site,'reading.json'),'utf8'));
    if(receipt.regions){result.code=codeBytes(files,receipt.regions);for(const row of result.code){const cap=limits.fixture_root_code?.[row.name];result.failures.push(...byteFailures('code '+row.name,row,{raw:cap?.raw,brotli:cap?.brotli,script:cap?.raw,script_brotli:cap?.brotli}));}}
    else if(limits.fixture_root_code)result.failures.push('Missing region receipt; rebuild the publication with --build');
    const publication=await publicationBytes(files,table,server.url,limits);
    result.documents=publication.documents;result.app_closure=publication.app;result.failures.push(...publication.failures);
    if(bytesOnly){writeFileSync(output,JSON.stringify(result,null,2));console.info(JSON.stringify({output,failures:result.failures}));return result;}
    for(const route of bar.route.filter(r=>!only||r.name===only)){
      for(const [profile,definition] of Object.entries(selected)){
        const row={route:route.name,profile,samples:[]};result.readings.push(row);
        if(journeysOnly){const p=await pageFor(definition);try{row.declared_checks=await declaredLeg(p,route,server.url);}catch(error){result.failures.push(`${route.name}/${profile}/journey: ${error.message}`);}finally{await p.close();}continue;}
        if(repeatOnly){
          await remeasureRepeat(row,definition,route,server,requests,result);
          continue;
        }
        for(let i=0;i<bar.measures.lcp.samples;i++){
          try{row.samples.push(await runSample(route,definition,server.url,resolve(traceDir,`${route.name}-${profile}-${i}.json`)));}
          catch(e){result.failures.push(`${route.name}/${profile}/${i}: ${e.message}`);}
        }
        if(row.samples.length){
          for(const metric of loadMetrics)row[metric]=summarize(row.samples.map(s=>s[metric]));
          if(route.measures.includes('inp'))for(const kind of inputKinds){
            const values=row.samples.flatMap(s=>s.interactions.filter(i=>i.kind===kind).map(i=>i.duration));
            row[kind]=values.every(Number.isFinite)?summarize(values):{pending:'Event Timing did not report every input'};
          }
          await remeasureRepeat(row,definition,route,server,requests,result);
          console.info(`${route.name}/${profile}: LCP ${row.lcp.median} [${row.lcp.min},${row.lcp.max}], CLS ${row.cls.median}; repeat ${row.repeat?.second.cache}, Back ${row.repeat?.back.restored}`);
        }
      }
      const sample=result.readings.find(r=>r.route===route.name)?.samples[0];
      if(sample){
        const names=[...new Set(sample.resources.filter(r=>new URL(r.url).origin===server.url.origin&&new URL(r.url).pathname!=='/favicon.ico').map(r=>{const u=new URL(r.url);return files.has(u.pathname.slice(1))?u.pathname.slice(1):documentFor(table,u.pathname+u.search).document;}))];
        const closure=closureFiles(files,documentFor(table,route.entry_url).document,new URL(route.entry_url,server.url).href,names);
        const value={route:route.name,files:closure,...measureBytes(files,closure)};result.bytes.push(value);
        if(route.name==='counter'&&value.script_brotli>bar.measures.script.counter_target)result.findings.push(`counter: ${value.script_brotli} Brotli script bytes > target ${bar.measures.script.counter_target}`);
        result.failures.push(...byteFailures(route.name,value,(()=>{const c=limits.fixture_root_routes[documentFor(table,route.entry_url).document];return {raw:c?.closure_raw,brotli:c?.closure_brotli,script:route.stateful_regions.length?c?.script:0,script_brotli:route.stateful_regions.length?c?.script_brotli:0};})()));
        if(route.stateful_regions.length===0&&value.script)result.findings.push(`${route.name}: static route delivers ${value.script} raw / ${value.script_brotli} Brotli script bytes`);
      }
      writeFileSync(output,JSON.stringify(result,null,2));
    }
    if(!repeatOnly&&!journeysOnly)result.failures.push(...validateCoverage({...bar,route:bar.route.filter(r=>!only||r.name===only)},Object.keys(selected),result.readings));
    for(const row of result.readings){
      const route=bar.route.find(r=>r.name===row.route),previous=retained?.reading?.find(r=>r.route===row.route&&r.profile===row.profile);
      if(!row.lcp)continue;
      if(row.profile==='mobile_lab'&&row.lcp.median>bar.measures.lcp.max_ms)result.findings.push(`${row.route}/${row.profile}: LCP ${row.lcp.median} > ${bar.measures.lcp.max_ms}`);
      if(row.cls.median>route.cls_max)result.findings.push(`${row.route}/${row.profile}: CLS ${row.cls.median} > ${route.cls_max}`);
      result.findings.push(...nominalInputFindings(row,bar.measures.inp.mac_target_ms));
      for(const [i, reading] of row.repeats.entries()){
        if(!reading.back.restored)result.findings.push(`${row.route}/${row.profile}/${i}: Back not restored: ${JSON.stringify(reading.back)}`);
        if(!reading.second.cache)result.findings.push(`${row.route}/${row.profile}/${i}: second visit waits for network`);
      }
      if(retained)result.failures.push(...timingFailures(row,previous,bar.measures,host));
    }
  }finally{server.stop(true);}
  writeFileSync(output,JSON.stringify(result,null,2));
  if(record&&!result.failures.length)recordLab(readingsPath,result,execFileSync('git',['rev-parse','HEAD'],{cwd:root,encoding:'utf8'}).trim(),{firstRecord,measures:bar.measures});
  console.info(JSON.stringify({output,failures:result.failures,findings:result.findings}));return result;
}
export async function buildPublication() {
  mkdirSync(resolve(root,'target'),{recursive:true});
  const parent=mkdtempSync(resolve(root,'target/wbar-build-')),site=resolve(parent,'site');
  const child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','bar','--','--exact','bar_publication'],{cwd:root,env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_BAR_SITE:site},stdout:'inherit',stderr:'inherit'});
  if(await child.exited!==0){rmSync(parent,{recursive:true,force:true});throw Error('The bar publication failed; fix its compiler or emitter diagnostic');}
  return {site,close:()=>rmSync(parent,{recursive:true,force:true})};
}
if (import.meta.main && process.argv.includes('--record-from')) {
  const {recordFromMain}=await import('./bar-attached.mjs');
  process.exitCode=recordFromMain(process.argv.slice(2));
} else if (import.meta.main && process.argv.includes('--attach')) {
  const {attachedMain}=await import('./bar-attached.mjs');
  process.exitCode=await attachedMain(process.argv.slice(2));
} else if(import.meta.main){
  const args=process.argv.slice(2);
  const arg=name=>args.includes(name)?args[args.indexOf(name)+1]:undefined;
  const profile=arg('--profile');
  if(args.includes('--profile')&&(!profile||profile.startsWith('--')))throw Error('Pass a profile name after --profile');
  const build=args.includes('--build')?await buildPublication():null;
  try{
    const result=await run({
      record:args.includes('--record'),firstRecord:args.includes('--first-record'),bytesOnly:args.includes('--bytes-only'),repeatOnly:args.includes('--repeat-only'),
      journeysOnly:args.includes('--journeys-only'),only:arg('--route'),profile,site:build?.site??arg('--site'),output:arg('--output'),
    });
    process.exitCode=result.failures.length?1:0;
  }finally{build?.close();}
}
