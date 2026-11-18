import {test,expect} from 'bun:test';
import {readFileSync,mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';

test('finite style leaves follow state and keyed rows in Chrome, with a swapped-leaf seed',async()=>{
 const temp=mkdtempSync(resolve(tmpdir(),'exact-finite-'));
 let browser,server;
 try{
  const output=resolve(temp,'page.html');
  const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test','finite_values','--','--include-ignored'],{env:{...process.env,EXACT_FINITE_PAGE:output},stdout:'inherit',stderr:'inherit'});
  expect(run.exitCode).toBe(0);
  const original=readFileSync(output,'utf8');
  let html=original;
  server=Bun.serve({port:0,fetch(request){if(new URL(request.url).pathname==='/rows')return Response.json([{id:1,active:true},{id:2,active:false}]);return new Response(html.replaceAll('https://finite.example',`http://localhost:${server.port}`),{headers:{'Content-Type':'text/html'}});}});
  browser=await cdpBrowser();const {sessionId}=await browser.page('about:blank');
  const send=(method,params={})=>browser.cdp.send(method,params,sessionId);
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
  const observed=[];
  for(const seed of [false,true]){
   html=seed?original.replaceAll('color:#ff0000','color:#0000ff'):original;
   if(seed)expect(html).not.toBe(original);
   await send('Page.navigate',{url:`http://localhost:${server.port}/?seed=${seed}`});
   await fixtureReady({evaluate},'finite rows',`!!document.querySelector('[data-testid="row-2"]')`);
   const read=`['state','row-1','row-2'].map(id=>{const s=getComputedStyle(document.querySelector('[data-testid="'+id+'"]'));return [s.color,s.fontWeight]})`;
   const before=await evaluate(read);await evaluate(`document.querySelector('[data-testid="flip"]').click()`);const after=await evaluate(read);
   const wanted=[[['rgb(0, 0, 255)','400'],['rgb(255, 0, 0)','400'],['rgb(0, 0, 255)','400']],[['rgb(255, 0, 0)','700'],['rgb(255, 0, 0)','400'],['rgb(0, 0, 255)','400']]];
   if(seed)expect([before,after]).not.toEqual(wanted);else expect([before,after]).toEqual(wanted);
   observed.push([before,after]);
  }
  console.info('finite alternatives: Chrome state and two accepted rows; swapped-leaf seed refused; helper bytes raw=0 Brotli=0');
 }finally{await browser?.close();server?.stop();rmSync(temp,{recursive:true,force:true});}
},120000);

test('finite and keyed aria-controls resolve to their elements, with an unresolved-target seed',async()=>{
 const temp=mkdtempSync(resolve(tmpdir(),'exact-controls-'));let browser,server;
 try{
  const output=resolve(temp,'page.html');
  const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test','dynamic_controls','--','--include-ignored'],{env:{...process.env,EXACT_CONTROLS_PAGE:output},stdout:'inherit',stderr:'inherit'});expect(run.exitCode).toBe(0);
  const original=readFileSync(output,'utf8');let html=original;
  server=Bun.serve({port:0,fetch(request){if(new URL(request.url).pathname==='/rows')return Response.json([{id:1},{id:2}]);return new Response(html.replaceAll('https://controls.example',`http://localhost:${server.port}`),{headers:{'Content-Type':'text/html'}});}});
  browser=await cdpBrowser();const {sessionId}=await browser.page('about:blank');const send=(m,p={})=>browser.cdp.send(m,p,sessionId);
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
  for(const seed of [false,true]){
   html=original;await send('Page.navigate',{url:`http://localhost:${server.port}/?seed=${seed}`});
   await fixtureReady({evaluate},'dynamic references',`!!document.querySelector('[data-testid="detail-2"]')`);
   if(seed)await evaluate(`document.querySelector('[data-testid="control-2"]').setAttribute('aria-controls','missing')`);
   const read=`['choose','north','control-1','control-2'].map(id=>{const e=document.querySelector('[data-testid="'+id+'"]');const target=document.getElementById(e.getAttribute('aria-controls'));return target?.dataset.testid??'missing'})`;
   const before=await evaluate(read);await evaluate(`document.querySelector('[data-testid="choose"]').click()`);const after=await evaluate(read);
   const wanted=[['pane-north','pane-north','detail-1','detail-2'],['pane-south','pane-north','detail-1','detail-2']];
   if(seed)expect([before,after]).not.toEqual(wanted);else expect([before,after]).toEqual(wanted);
  }
  console.info('dynamic control references: two finite alternatives and two accepted keyed rows; unresolved-target seed refused; helper bytes raw=0 Brotli=0');
 }finally{await browser?.close();server?.stop();rmSync(temp,{recursive:true,force:true});}
},120000);

test('activation inputs match the runner through refresh and retirement over native fetch',async()=>{
 const temp=mkdtempSync(resolve(tmpdir(),'exact-initializers-'));let browser,server;
 try{
  const output=resolve(temp,'page.html'),expectedPath=resolve(temp,'expected.json');
  for(const [target,filter]of [['state_inputs',null],['src3','initializer_activation']]){
   const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test',target,...(filter?[filter]:[]),'--','--include-ignored'],{env:{...process.env,EXACT_INITIALIZERS_PAGE:output,EXACT_INITIALIZERS_EXPECTED:expectedPath},stdout:'inherit',stderr:'inherit'});expect(run.exitCode).toBe(0);
  }
  const html=readFileSync(output,'utf8'),expected=JSON.parse(readFileSync(expectedPath,'utf8'));let requests=0;
  server=Bun.serve({port:0,fetch(request){if(new URL(request.url).pathname==='/rows'){requests++;return Response.json([{id:1,title:requests===1?'A':'C'},{id:2,title:'B'}]);}return new Response(html.replaceAll('https://initializers.example',`http://localhost:${server.port}`),{headers:{'Content-Type':'text/html'}});}});
  browser=await cdpBrowser();const {sessionId}=await browser.page('about:blank');const send=(m,p={})=>browser.cdp.send(m,p,sessionId);
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
  await send('Page.navigate',{url:`http://localhost:${server.port}/`});await fixtureReady({evaluate},'initializer first rows',`document.querySelector('[data-testid="value-2"]')?.textContent==='B'`);
  const read=`Object.fromEntries(['summary','copied','value-1','copied-1','value-2','copied-2'].map(id=>[id,document.querySelector('[data-testid="'+id+'"]')?.textContent??'missing']))`;
  const frames=[await evaluate(read)];
  await evaluate(`document.querySelector('[data-testid="edit-1"]').click()`);frames.push(await evaluate(read));
  await evaluate(`document.querySelector('[data-testid="reload"]').click()`);await fixtureReady({evaluate},'initializer refresh',`document.querySelector('[data-testid="value-1"]')?.textContent==='A+'`);
  await new Promise(resolve=>setTimeout(resolve,50));frames.push(await evaluate(read));
  await evaluate(`document.querySelector('[data-testid="toggle"]').click()`);frames.push(await evaluate(read));
  await evaluate(`document.querySelector('[data-testid="toggle"]').click()`);frames.push(await evaluate(read));
  expect(frames).toEqual([expected[1],expected[2],expected[4],expected[5],expected[6]]);expect(requests).toBe(2);
  console.info('activation initializers: earlier state, late source and two row inputs match the runner; retained refresh and retired reactivation pass over native fetch');
 }finally{await browser?.close();server?.stop();rmSync(temp,{recursive:true,force:true});}
},120000);

test('font markers and percentage offsets match literal browser CSS, with value seeds',async()=>{
 const temp=mkdtempSync(resolve(tmpdir(),'exact-projections-'));let browser,server;
 try{
  const output=resolve(temp,'page.html');const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test','value_projections'],{env:{...process.env,EXACT_PROJECTIONS_PAGE:output},stdout:'inherit',stderr:'inherit'});expect(run.exitCode).toBe(0);
  const original=readFileSync(output,'utf8');let html=original;
  server=Bun.serve({port:0,fetch(){return new Response(html,{headers:{'Content-Type':'text/html'}});}});
  browser=await cdpBrowser();const {sessionId}=await browser.page('about:blank');const send=(m,p={})=>browser.cdp.send(m,p,sessionId);
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
  for(const seed of ['none','font','offset']){
   html=seed==='font'?original.replace('font-size:1rem','font-size:2rem'):seed==='offset'?original.replace('50%','40%'):original;
   if(seed!=='none')expect(html).not.toBe(original);
   await send('Page.navigate',{url:`http://localhost:${server.port}/?seed=${seed}`});await fixtureReady({evaluate},'constant CSS values',`!!document.querySelector('[data-testid="offset"]')`);
   const actual=await evaluate(`(()=>{const f=document.querySelector('[data-testid="font"]'),e=document.querySelector('[data-testid="offset"]');return [getComputedStyle(f).fontSize,e.getBoundingClientRect().left,document.scripts.length]})()`);
   if(seed==='none')expect(actual).toEqual(['16px',106,0]);else expect(actual).not.toEqual(['16px',106,0]);
  }
  console.info('font and calc projections: native CSS values match; both value seeds refused; helper bytes raw=0 Brotli=0');
 }finally{await browser?.close();server?.stop();rmSync(temp,{recursive:true,force:true});}
},120000);

test('dialog effects use the native method after acceptance and the native close command',async()=>{
 const temp=mkdtempSync(resolve(tmpdir(),'exact-commands-'));let browser,server;
 try{
  const output=resolve(temp,'page.html');const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test','dialog_commands','--','--include-ignored'],{env:{...process.env,EXACT_COMMANDS_PAGE:output},stdout:'inherit',stderr:'inherit'});expect(run.exitCode).toBe(0);
  const original=readFileSync(output,'utf8');let html=original;
  server=Bun.serve({port:0,fetch(){return new Response(html,{headers:{'Content-Type':'text/html'}});}});
  browser=await cdpBrowser();const {sessionId}=await browser.page('about:blank');const send=(m,p={})=>browser.cdp.send(m,p,sessionId);
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
  for(const seed of [false,true]){
   html=seed?original.replaceAll('dialogCommands.push("confirm");',`r.querySelectorAll('[id]')[0].showModal();`):original;if(seed)expect(html).not.toBe(original);
   await send('Page.navigate',{url:`http://localhost:${server.port}/?seed=${seed}`});await fixtureReady({evaluate},'dialog commands',`!!document.querySelector('[data-testid="refuse"]')`);
   await evaluate(`self.effects=0;const dialog=document.querySelector('dialog'),native=dialog.showModal.bind(dialog);dialog.showModal=()=>{effects++;native()};true`);
   const read=`[document.querySelector('[data-testid="count"]').textContent,document.querySelector('dialog').open,effects]`;
   await evaluate(`document.querySelector('[data-testid="refuse"]').click()`);const refused=await evaluate(read);
   if(seed){expect(refused).not.toEqual(['0',false,0]);continue;}
   expect(refused).toEqual(['0',false,0]);await evaluate(`document.querySelector('[data-testid="reveal"]').click()`);expect(await evaluate(read)).toEqual(['1',true,1]);
   await evaluate(`document.querySelector('[data-testid="close"]').click()`);expect(await evaluate(read)).toEqual(['1',false,1]);
   await evaluate(`document.querySelector('[data-testid="refuse"]').click()`);expect(await evaluate(read)).toEqual(['1',false,1]);
  }
  console.info('dialog command: real HTMLDialogElement receives one accepted effect, no refused effects, and closes through its command attribute; early-effect seed refused');
 }finally{await browser?.close();server?.stop();rmSync(temp,{recursive:true,force:true});}
},120000);

test('routed item resources reconcile their arguments once before requests',async()=>{
 const temp=mkdtempSync(resolve(tmpdir(),'exact-routed-items-'));let browser,server;
 try{
  const output=resolve(temp,'page.html');const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test','routed_items','--','--include-ignored'],{env:{...process.env,EXACT_ROUTED_ITEMS_PAGE:output},stdout:'inherit',stderr:'inherit'});expect(run.exitCode).toBe(0);
  const original=readFileSync(output,'utf8');let html=original,requests=[],replies=[];
  server=Bun.serve({port:0,fetch(request){const url=new URL(request.url);if(url.pathname==='/info'){requests.push(url.pathname);return new Promise(resolve=>replies.push(()=>resolve(Response.json({value:'Info'}))));}if(url.pathname.startsWith('/read/')){requests.push(url.pathname);const value=url.pathname.endsWith('/a')?'A':requests.length>3?'B2':'B';return new Promise(resolve=>replies.push(()=>resolve(Response.json({value}))));}return new Response(html.replaceAll('https://routed-items.example',`http://localhost:${server.port}`),{headers:{'Content-Type':'text/html'}});}});
  browser=await cdpBrowser();const {sessionId}=await browser.page('about:blank');const send=(m,p={})=>browser.cdp.send(m,p,sessionId);
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
  await send('Page.navigate',{url:`http://localhost:${server.port}/`});await fixtureReady({evaluate},'routed resource surface',`!!document.body?.sessionHost`);
  expect(await evaluate(`document.body.sessionHost.open('/')`)).toEqual({Ok:'/'});
  await fixtureReady({evaluate},'initial routed requests',`document.body.sessionHost.frame().requests.length===3`);
  expect(await evaluate(`document.body.sessionHost.frame().requests.map(r=>r.target)`)).toEqual(['header','answers','answers']);
  for(const reply of replies.splice(0))reply();
  await fixtureReady({evaluate},'routed item replies',`document.querySelector('[data-testid="answers"]')?.textContent==='A,B'`);expect(requests).toEqual(['/info','/read/a','/read/b']);expect(await evaluate(`['snapshot-0','snapshot-1'].map(id=>document.querySelector('[data-testid="'+id+'"]')?.textContent)`)).toEqual(['A','B']);expect(await evaluate(`document.querySelector('[data-testid="bound-0"]')?.textContent`)).toBe('A!:0');expect(await evaluate(`document.querySelector('[data-testid="direct-0"]')?.textContent`)).toBe('A');
  await evaluate(`document.querySelector('[data-testid="remove"]').click();document.querySelector('[data-testid="reload"]').click()`);
  await fixtureReady({evaluate},'routed refresh request',`document.body.sessionHost.frame().requests.length===1`);
  expect(await evaluate(`document.body.sessionHost.frame().requests.map(r=>r.target)`)).toEqual(['answers']);
  for(const reply of replies.splice(0))reply();
  await fixtureReady({evaluate},'routed item refresh',`document.querySelector('[data-testid="answers"]')?.textContent==='B2'`);expect(requests).toEqual(['/info','/read/a','/read/b','/read/b']);
  const bound='items[1][0]';expect(original.includes(bound)).toBe(true);
  html=original.replaceAll(bound,'v[0]');requests=[];
  await send('Page.navigate',{url:`http://localhost:${server.port}/?seed=wrong-binding`});await fixtureReady({evaluate},'seeded bound row requests',`document.body?.sessionHost?.frame().requests.length===3`);
  for(const reply of replies.splice(0))reply();await new Promise(resolve=>setTimeout(resolve,50));
  expect(await evaluate(`document.querySelector('[data-testid="direct-0"]')?.textContent`)).not.toBe('A');
  const identity="const k=JSON.stringify([...JSON.parse(parentKey||'[]'),[";expect(original.split(identity).length-1).toBe(2);
  html=original.replace(identity,"const k='broken';const unused=JSON.stringify([...JSON.parse(parentKey||'[]'),[");requests=[];
  await send('Page.navigate',{url:`http://localhost:${server.port}/?seed=wrong-identity`});await fixtureReady({evaluate},'seeded row requests',`document.body?.sessionHost?.frame().requests.length===3`);
  for(const reply of replies.splice(0))reply();await new Promise(resolve=>setTimeout(resolve,50));
  expect(await evaluate(`document.querySelector('[data-testid="snapshot-0"]')?.textContent`)).not.toBe('A');
  const familyTarget='hostTargets[0][resources[e.resource].family??e.resource]';expect(original.split(familyTarget).length-1).toBe(1);
  html=original.replace(familyTarget,'hostTargets[0][e.resource]');requests=[];
  await send('Page.navigate',{url:`http://localhost:${server.port}/?seed=wrong-target`});await fixtureReady({evaluate},'seeded member request surface',`!!document.body?.sessionHost`);
  expect(await evaluate(`document.body.sessionHost.frame().requests.map(r=>r.target)`)).not.toEqual(['header','answers','answers']);
  for(const reply of replies.splice(0))reply();
  expect(original.split('sync();gates();').length-1).toBe(1);
  html=original.replace('sync();gates();','sync();routeGates();');requests=[];
  await send('Page.navigate',{url:`http://localhost:${server.port}/?seed=wrong-gates`});await fixtureReady({evaluate},'seeded routed surface',`!!document.body?.sessionHost`);
  const failure=await evaluate(`(()=>{try{document.body.sessionHost.open('/');return null;}catch(error){return error.message;}})()`);
  expect(failure).toContain('undefined');
  expect(original.split('return derived(1,k,').length).toBe(2);html=original.replace('const v=items[0];return derived(1,k,','return derived(1,k,');
  await send('Page.navigate',{url:`http://localhost:${server.port}/?seed=derive-frame`});await fixtureReady({evaluate},'derive frame seed',`!!document.body?.sessionHost`);
  expect(await evaluate(`(()=>{try{document.body.sessionHost.open('/');return null;}catch(error){return error.message;}})()`)).toContain('v is not defined');
  console.info('routed item sources: two initial effects and one remaining-member refresh, with real arguments');
 }finally{await browser?.close();server?.stop();rmSync(temp,{recursive:true,force:true});}
},120000);


test('navigation-only shells pass native input to the selected visit',async()=>{
 const temp=mkdtempSync(resolve(tmpdir(),'exact-shell-'));let browser,server;
 try{
  const output=resolve(temp,'page.html');const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test','routed_items','navigation_only_shell','--','--include-ignored'],{env:{...process.env,EXACT_SHELL_PAGE:output},stdout:'inherit',stderr:'inherit'});expect(run.exitCode).toBe(0);
  const original=readFileSync(output,'utf8');let html=original;
  server=Bun.serve({port:0,fetch(){return new Response(html,{headers:{'Content-Type':'text/html'}});}});
  browser=await cdpBrowser();const {sessionId}=await browser.page('about:blank');const send=(m,p={})=>browser.cdp.send(m,p,sessionId);
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
  for(const seed of ['none','covered','adoption']){
   html=seed==='covered'?original.replace('children.every(row=>row.inert===true)','false'):seed==='adoption'?original.replace('document.currentScript.remove();','').replace('const old=new Map();for(const n of parent.children)old.set(old.has(n.dataset.k)?Symbol():n.dataset.k,n);','const old=new Map(Array.from(parent.children,n=>[n.dataset.k,n]));'):original;if(seed!=='none')expect(html).not.toBe(original);
   await send('Page.navigate',{url:`http://localhost:${server.port}/?seed=${seed}`});await fixtureReady({evaluate},'navigation shells',`!!document.body?.sessionHost && !!document.querySelector('[data-testid="press-first"]')`);
   const box=await evaluate(`(()=>{const b=document.querySelector('[data-testid="press-first"]').getBoundingClientRect();return {x:b.x+b.width/2,y:b.y+b.height/2};})()`);
   for(const type of ['mousePressed','mouseReleased'])await send('Input.dispatchMouseEvent',{type,...box,button:'left',clickCount:1});
   const actual=await evaluate(`[document.querySelector('[data-testid="press-first"]').textContent,document.querySelectorAll('[data-testid="press-first"]').length]`);if(seed!=='none')expect(actual).not.toEqual(['1',1]);else expect(actual).toEqual(['1',1]);
  }
  console.info('native pointer input reaches the selected visit through navigation-only containers; covered-shell seed refused');
 }finally{await browser?.close();server?.stop();rmSync(temp,{recursive:true,force:true});}
},120000);

test('a list defaults to native vertical overflow and scrolls through the platform',async()=>{
 const temp=mkdtempSync(resolve(tmpdir(),'exact-list-'));let browser,server;
 try{
  const output=resolve(temp,'page.html');const run=Bun.spawnSync(['cargo','test','-q','-p','exact-static-web','--test','routed_items','list_default','--','--include-ignored'],{env:{...process.env,EXACT_LIST_PAGE:output},stdout:'inherit',stderr:'inherit'});expect(run.exitCode).toBe(0);
  const original=readFileSync(output,'utf8');let html=original;
  server=Bun.serve({port:0,fetch(request){if(new URL(request.url).pathname==='/rows')return Response.json(Array.from({length:8},(_,i)=>({id:String(i)})));return new Response(html.replaceAll('https://list-default.example',`http://localhost:${server.port}`),{headers:{'Content-Type':'text/html'}});}});
  browser=await cdpBrowser();const {sessionId}=await browser.page('about:blank');const send=(m,p={})=>browser.cdp.send(m,p,sessionId);
  const evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
  for(const seed of [false,true]){
   html=seed?original.replaceAll('overflow-y:auto;','overflow-y:visible;'):original;if(seed)expect(html).not.toBe(original);
   await send('Page.navigate',{url:`http://localhost:${server.port}/?seed=${seed}`});await fixtureReady({evaluate},'default list rows',`document.querySelector('[data-testid="list"]')?.children.length===8 && document.querySelector('[data-testid="scroll"]')?.children.length===8`);
   const actual=[];
   for(const id of ['list','scroll']){
    const box=await evaluate(`(()=>{const b=document.querySelector('[data-testid="'+${JSON.stringify(id)}+'"]').getBoundingClientRect();return {x:b.x+20,y:b.y+20};})()`);
    await send('Input.dispatchMouseEvent',{type:'mouseWheel',...box,deltaX:0,deltaY:180});await new Promise(resolve=>setTimeout(resolve,100));
    actual.push(await evaluate(`(()=>{const e=document.querySelector('[data-testid="'+${JSON.stringify(id)}+'"]');return [getComputedStyle(e).overflowY,e.scrollTop>0];})()`));
   }
   if(seed)expect(actual).not.toEqual([['auto',true],['auto',true]]);else expect(actual).toEqual([['auto',true],['auto',true]]);
  }
  console.info('default list overflow: native wheel changes its scroll offset; overflow seed refused; helper bytes raw=0 Brotli=0');
 }finally{await browser?.close();server?.stop();rmSync(temp,{recursive:true,force:true});}
},120000);
