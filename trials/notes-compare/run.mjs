import {resolve,join,dirname} from 'node:path';
import {cpus,totalmem,arch,release} from 'node:os';
import {mkdirSync,writeFileSync,readFileSync} from 'node:fs';
import {serve,inventory,compress} from './server.mjs';
import {install,visible,ready} from './probe.mjs';
import {blocking} from './analyze.mjs';
const [two,three,out='trials/notes-compare/raw']=process.argv.slice(2);
if(!two||!three||!process.env.PLAYWRIGHT_MODULE)throw Error('Use PLAYWRIGHT_MODULE=/path/to/playwright-core/index.mjs bun run.mjs EXACT2_BUILD EXACT3_BUILD [OUTPUT]');
const {chromium}=await import(process.env.PLAYWRIGHT_MODULE);
const chrome=process.env.CHROME??'/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
mkdirSync(out,{recursive:true});
const save=(name,value)=>writeFileSync(join(out,name+'.json'),JSON.stringify(value,null,2)+'\n');
const fixtures=resolve('apps/notes/data');
const servers=await Promise.all([serve(resolve(two),'exact2',fixtures),serve(resolve(three),'exact3',fixtures)]);
const browser=await chromium.launch({executablePath:chrome,headless:true,args:['--disable-background-networking','--disable-extensions']});
const profiles={fast:{cpu:1,latency:0,downloadThroughput:-1,uploadThroughput:-1},slow:{cpu:4,latency:150,downloadThroughput:1600000/8,uploadThroughput:750000/8}};
const metadata={browser:browser.version(),viewport:{width:1200,height:800},profiles,fixtureDelay:80,repetitions:15,exact3:process.env.EXACT3_COMMIT,exact2:process.env.EXACT2_COMMIT,sourceChanges:[],runtime:Bun.version,driverVersion:JSON.parse(readFileSync(join(dirname(process.env.PLAYWRIGHT_MODULE),'package.json'))).version,hardware:{cpu:cpus()[0].model,memoryBytes:totalmem(),architecture:arch(),kernel:release()}};save('conditions',metadata);
async function tab(server,profile='fast',js=true,observe=true){
  const context=await browser.newContext({viewport:metadata.viewport,javaScriptEnabled:js,serviceWorkers:'block'}),page=await context.newPage(),cdp=await context.newCDPSession(page),requests=[],responses=[],failures=[],errors=[];
  await cdp.send('Network.enable');await cdp.send('Performance.enable');
  const p=profiles[profile];await cdp.send('Emulation.setCPUThrottlingRate',{rate:p.cpu});await cdp.send('Network.emulateNetworkConditions',{offline:false,latency:p.latency,downloadThroughput:p.downloadThroughput,uploadThroughput:p.uploadThroughput,connectionType:p.cpu===1?'none':'cellular3g'});
  cdp.on('Network.requestWillBeSent',e=>requests.push({id:e.requestId,type:e.type,url:e.request.url.replace(server.origin,''),method:e.request.method,body:e.request.postData??'',timestamp:e.timestamp}));
  cdp.on('Network.responseReceived',e=>responses.push({id:e.requestId,type:e.type,url:e.response.url.replace(server.origin,''),status:e.response.status,mime:e.response.mimeType,cache:e.response.fromDiskCache??false,headers:e.response.headers}));
  cdp.on('Network.loadingFailed',e=>failures.push({id:e.requestId,canceled:e.canceled,error:e.errorText}));
  page.on('pageerror',e=>errors.push(e.message));
  await page.addInitScript(install,{measure:observe});
  return {context,page,cdp,requests,responses,failures,errors,close:()=>context.close()};
}
async function present(t,expression){return t.page.evaluate(`present(()=>${expression})`)}
async function load(t,s,route='/'){await t.page.goto(s.origin+route,{waitUntil:'load'});return present(t,ready(route))}
async function stats(t){const values=Object.fromEntries((await t.cdp.send('Performance.getMetrics')).metrics.map(m=>[m.name,m.value]));return {heap:values.JSHeapUsedSize,nodes:values.Nodes,documents:values.Documents,scriptEvaluationMs:values.ScriptDuration*1000,taskMs:values.TaskDuration*1000}}
async function snapshot(t,s,label){
  await t.page.evaluate('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))');
  const body=await t.page.evaluate(`({visible:${visible},url:location.pathname+location.search,title:document.title,focus:{tag:document.activeElement.tagName,id:document.activeElement.getAttribute('data-testid'),label:document.activeElement.getAttribute('aria-label')},scroll:{x:scrollX,y:scrollY,elements:[...document.querySelectorAll('*')].filter(n=>n.scrollTop||n.scrollLeft).map(n=>({tag:n.tagName,id:n.getAttribute('data-testid'),x:n.scrollLeft,y:n.scrollTop}))},requests:readings.requests})`);
  const h=await t.cdp.send('Page.getNavigationHistory');body.history={index:h.currentIndex,entries:h.entries.map(e=>({url:e.url.replace(s.origin,''),title:e.title}))};
  body.accessibility=(await t.cdp.send('Accessibility.getFullAXTree')).nodes.filter(n=>!n.ignored).map(n=>({role:n.role?.value,name:n.name?.value,value:n.value?.value}));
  await t.page.screenshot({path:join(out,s.kind+'-'+label.replaceAll(/[^a-z0-9]+/g,'-')+'.png')});
  body.tabs=[];await t.page.evaluate('self.__tabFocus=document.activeElement;document.body.tabIndex=-1;document.body.focus();document.body.removeAttribute("tabindex")');
  for(let n=0;n<6;n++){await t.page.keyboard.press('Tab');body.tabs.push(await t.page.evaluate(`({tag:document.activeElement.tagName,id:document.activeElement.getAttribute('data-testid'),label:document.activeElement.getAttribute('aria-label'),text:document.activeElement.innerText??''})`))}
  await t.page.evaluate('document.activeElement.blur();if(self.__tabFocus?.isConnected)self.__tabFocus.focus();delete self.__tabFocus');
  return {label,...body,openPages:t.context.pages().map(p=>p.url().replace(s.origin,'')),sent:[...s.state.requests],aborted:[...s.state.aborted],networkFailures:[...t.failures],errors:[...t.errors]};
}
function reset(s){Object.assign(s.state,{delay:80,fail:false,saved:false,holdList:false,held:[],requests:[],aborted:[]})}
const loads=[],interactions=[],memory=[],behaviour=[],noScript=[],network=[];
try{
  for(const s of servers){
    const files=inventory(s.kind==='exact2'?resolve(two):resolve(three));save(s.kind+'-inventory',files);
    for(const profile of !process.env.COMPARE_PHASE||process.env.COMPARE_PHASE==='loading'?Object.keys(profiles):[])for(const route of ['/','/notes/2'])for(let repeat=0;repeat<15;repeat++){
      reset(s);const t=await tab(s,profile);
      try{const content=await load(t,s,route);await t.page.waitForTimeout(250);
        const entries=await t.page.evaluate('readings');
        const tasks=entries.tasks.filter(e=>e.startTime<content),fcp=entries.paint.find(e=>e.name==='first-contentful-paint')?.startTime??null;
        loads.push({side:s.kind,profile,route,repeat,content,fcp:entries.paint.find(e=>e.name==='first-contentful-paint')?.startTime??null,lcp:entries.lcp.at(-1)?.startTime??null,tbt:blocking(entries.tasks,fcp,content+250),blockingBeforeContent:blocking(entries.tasks,0,content),longTasks:tasks.length,cls:entries.shifts.filter(e=>!e.hadRecentInput).reduce((a,e)=>a+e.value,0),...await stats(t),entries,errors:t.errors});
        if(repeat===0)network.push({side:s.kind,profile,route,requests:t.requests,responses:t.responses,resources:await t.page.evaluate('performance.getEntriesByType("resource").map(e=>e.toJSON())')});
      }catch(e){loads.push({side:s.kind,profile,route,repeat,error:String(e),errors:t.errors});}finally{await t.close()}
      save('loads',loads);console.log('load',s.kind,profile,route,repeat);
    }
    for(const profile of process.env.COMPARE_PHASE?[]:Object.keys(profiles))for(let repeat=0;repeat<15;repeat++){
      reset(s);const t=await tab(s,profile);try{
        await load(t,s);const start=await t.page.evaluate('performance.now()');await t.page.getByTestId('row-2').click();const detail=await present(t,ready('/notes/2'));
        const keys=[];await t.page.getByTestId('title').click();
        for(const char of 'abcdefghij'){const before=await t.page.evaluate('performance.now()');await t.page.keyboard.type(char);const end=await t.page.evaluate('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(()=>r(performance.now()))))');keys.push(end-before)}
        const before=await t.page.evaluate('performance.now()'),base=t.requests.length;
        const reply=t.page.waitForResponse(r=>r.url().includes('/__data/notes/2')&&r.request().method()==='PATCH');
        await t.page.getByTestId('save').click();const response=await reply;await response.finished();
        const answered=await t.page.evaluate('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(()=>r(performance.now()))))');
        const sent=await t.page.evaluate('readings.requests.filter(r=>r.method==="PATCH").at(-1)?.start');
        const backStart=await t.page.evaluate('performance.now()');await t.page.goBack();const list=await present(t,`!!document.querySelector('[data-testid="row-2"]')`);
        interactions.push({side:s.kind,profile,repeat,rowMs:detail-start,keyMs:keys,saveRequestMs:sent-before,saveAnsweredMs:answered-before,backMs:list-backStart,events:await t.page.evaluate('readings.events'),requests:t.requests.slice(base),errors:t.errors});
      }catch(e){interactions.push({side:s.kind,profile,repeat,error:String(e),errors:t.errors})}finally{await t.close()}
      save('interactions',interactions);console.log('interaction',s.kind,profile,repeat);
    }
    if(!process.env.COMPARE_PHASE||process.env.COMPARE_PHASE==='memory'){
    reset(s);let t=await tab(s,'fast',true,false);try{
      await load(t,s);await t.cdp.send('HeapProfiler.collectGarbage');const before=await stats(t),cycles=[];
      for(let i=0;i<20;i++){await t.page.getByTestId('row-2').click();await present(t,ready('/notes/2'));await t.page.goBack();await present(t,`!!document.querySelector('[data-testid="row-2"]')`);await t.cdp.send('HeapProfiler.collectGarbage');cycles.push(await stats(t))}
      memory.push({side:s.kind,before,cycles,after:cycles.at(-1)});
      network.push({side:s.kind,leg:'warm navigation',requests:t.requests,responses:t.responses});
    }finally{await t.close()}
    for(const route of ['/','/notes/2']){reset(s);const t=await tab(s,'fast',false);try{await t.page.goto(s.origin+route);noScript.push({side:s.kind,route,text:await t.page.locator('body').innerText(),inputs:await t.page.locator('input').count(),buttons:await t.page.locator('button').allTextContents()})}finally{await t.close()}}
    }
    if(!process.env.COMPARE_PHASE||process.env.COMPARE_PHASE==='behaviour'){
    reset(s);let t=await tab(s);const frames=[];
    async function step(label,act){try{if(act)await act();frames.push(await snapshot(t,s,label))}catch(e){frames.push({label,error:String(e)})}save('behaviour-'+s.kind,frames)}
    try{
      await step('open list',()=>load(t,s));
      s.state.delay=1000;await step('press row while detail pending',()=>t.page.getByTestId('row-2').click());
      await step('Back cancels detail',()=>t.page.goBack());s.state.delay=80;
      await step('cached list',()=>present(t,`!!document.querySelector('[data-testid="row-2"]')`));
      await step('abandoned detail answer is harmless',()=>t.page.waitForTimeout(1100));
      await step('press row and answer detail',async()=>{await t.page.getByTestId('row-2').click();await present(t,ready('/notes/2'))});
      await step('type draft',()=>t.page.getByTestId('title').fill('Ideas, sorted'));
      s.state.fail=true;s.state.holdList=true;await step('failed save',async()=>{await t.page.getByTestId('save').click();await present(t,`!!document.querySelector('[data-testid="error"]')`)});
      s.state.fail=false;s.state.holdList=true;
      await step('retry save with list refresh held',async()=>{const r=t.page.waitForResponse(r=>r.request().method()==='PATCH');await t.page.getByTestId('save').click();await(await r).finished();await t.page.waitForTimeout(120)});
      await step('Back before slow list answer',()=>t.page.goBack());
      await step('release list answer',async()=>{s.state.holdList=false;for(const f of s.state.held.splice(0))f();await t.page.waitForTimeout(150)});
      await step('Forward after Back',()=>t.page.goForward());
      await step('reload detail',async()=>{await t.page.reload();await t.page.waitForTimeout(250)});
      await step('unknown route',async()=>{await t.page.goto(s.origin+'/nowhere');await t.page.waitForTimeout(250)});
      await step('Back from unknown route',()=>t.page.goBack());
      await step('cold missing note',async()=>{await t.page.goto(s.origin+'/notes/999');await t.page.waitForTimeout(300)});
      await step('modified row click',async()=>{reset(s);await load(t,s);await t.page.getByTestId('row-2').click({modifiers:['Meta']});await t.page.waitForTimeout(250)});
      behaviour.push({side:s.kind,frames});
    }finally{await t.close()}
    reset(s);t=await tab(s);try{await load(t,s,'/notes/2');behaviour.push({side:s.kind,coldDetail:await snapshot(t,s,'cold detail')})}finally{await t.close()}
    }
  }
  if(!process.env.COMPARE_PHASE||process.env.COMPARE_PHASE==='memory'){save('network',process.env.COMPARE_PHASE==='memory'?[...JSON.parse(readFileSync(join(out,'network.json'))).filter(r=>r.leg!=='warm navigation'),...network]:network);save('memory',memory);save('no-script',noScript)}if(process.env.COMPARE_PHASE==='loading')save('network',[...network,...JSON.parse(readFileSync(join(out,'network.json'))).filter(r=>r.leg==='warm navigation')]);if(!process.env.COMPARE_PHASE||process.env.COMPARE_PHASE==='behaviour')save('behaviour',behaviour);
}finally{await browser.close();for(const s of servers)await s.close()}
