import {test, beforeAll, afterAll} from 'bun:test';
import {mkdtempSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {emittedTests} from '../routes-publication.mjs';import {keyboardTests} from '../keyboard-browser.mjs';
let chrome, profile, socket, serial=0;
const pending=new Map(),listeners=new Set(),errors=new Map(),network=new Map();
function call(method,params={},sessionId) {
  const id=++serial;return new Promise((resolve,reject)=>{
    const timeout=setTimeout(()=>{pending.delete(id);reject(Error(`${method} deadline`));},10000);
    pending.set(id,{resolve,reject,timeout});socket.send(JSON.stringify({id,method,params,sessionId}));
  });
}
function event(method,sessionId) {
  return new Promise((resolve,reject)=>{
    const timer=setTimeout(()=>{listeners.delete(listener);reject(Error(`${method} deadline`));},10000);
    const listener=m=>{if(m.method===method&&m.sessionId===sessionId){clearTimeout(timer);listeners.delete(listener);resolve(m.params);}};listeners.add(listener);
  });
}
beforeAll(async()=>{
  profile=mkdtempSync(join(tmpdir(),'exact-routes-'));
  const executable=process.env.CHROME??(process.platform==='darwin'?'/Applications/Google Chrome.app/Contents/MacOS/Google Chrome':Bun.which('google-chrome'));
  if(!executable)throw Error('Install Chrome or set CHROME');
  chrome=Bun.spawn([executable,'--no-sandbox','--headless=new','--remote-debugging-port=0',`--user-data-dir=${profile}`,'--no-first-run','--disable-background-networking','about:blank'],{stdout:'ignore',stderr:'pipe'});
  const reader=chrome.stderr.getReader();let output='';
  while(!output.includes('DevTools listening on ')){const {done,value}=await reader.read();if(done)throw Error(output);output+=new TextDecoder().decode(value);}
  const endpoint=output.match(/DevTools listening on (ws:\/\/\S+)/)[1];
  (async()=>{while(!(await reader.read()).done){}})().catch(()=>{});
  socket=new WebSocket(endpoint);await new Promise((resolve,reject)=>{socket.onopen=resolve;socket.onerror=reject;});
  socket.onmessage=({data})=>{
    const m=JSON.parse(data);if(m.id){const p=pending.get(m.id);if(p){pending.delete(m.id);clearTimeout(p.timeout);m.error?p.reject(Error(JSON.stringify(m.error))):p.resolve(m.result);}}
    else {const net=network.get(m.sessionId);if(net){
      if(m.method==='Page.frameNavigated'&&!m.params.frame.parentId)net.loader=m.params.frame.loaderId;
      if(m.method==='Network.requestWillBeSent'){const ticket=/\/__work\/(\d+)$/.exec(m.params.request.url)?.[1];if(ticket)net.requests.set(m.params.requestId,{ticket:Number(ticket),loader:m.params.loaderId});}
      if(m.method==='Network.loadingFailed'&&m.params.canceled){const request=net.requests.get(m.params.requestId);if(request)net.cancelled.push(request);}
    }if(m.method==='Runtime.exceptionThrown'){if(!errors.has(m.sessionId))errors.set(m.sessionId,[]);errors.get(m.sessionId).push(m.params);}for(const f of listeners)f(m);}
  };
},30000);
afterAll(async()=>{
  if(socket?.readyState===1)await call('Browser.close').catch(()=>{});
  if(chrome){const timer=setTimeout(()=>chrome.kill(),5000);try{await chrome.exited;}finally{clearTimeout(timer);}}
  if(profile)rmSync(profile,{recursive:true,force:true});
},10000);
async function tab() {
  const {targetId}=await call('Target.createTarget',{url:'about:blank'});
  const {sessionId}=await call('Target.attachToTarget',{targetId,flatten:true});
  const send=(method,params)=>call(method,params,sessionId);
  network.set(sessionId,{requests:new Map(),cancelled:[],loader:null});await send('Network.enable');await send('Page.enable');await send('Runtime.enable');
  return {sessionId,call:send,aborts:()=>{const n=network.get(sessionId);return n.cancelled.filter(r=>r.loader===n.loader).map(r=>r.ticket);},errors:()=>errors.get(sessionId)||[],
    async reload(){const loaded=event('Page.loadEventFired',sessionId);await send('Page.reload');await loaded;},
    async navigate(url){const loaded=event('Page.loadEventFired',sessionId);await send('Page.navigate',{url});await loaded;},
    async evaluate(expression){const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;},
    close:()=>call('Target.closeTarget',{targetId}),
  };
}
emittedTests({test,tab});keyboardTests({test,tab});
if(process.env.EXACT_ROUTES_SHELL)test('routes shell binds the requested URL before activation',async()=>{
  const {publication}=await import('../routes-publication.mjs'),{siteFor}=await import('../routes-browser.mjs');
  const server=publication(process.env.EXACT_ROUTES_SHELL);
  await siteFor(server.handler,async origin=>{
    for(const [raw,url,query,fragment='']of [['/','/',''],['/items/a','/items/a',''],['/items/a#end','/items/a','','end'],['/items/a#heading','/items/a','','heading'],['/missing?q=a+b','/missing?q=a%2Bb','a+b'],['/items/%61?q=a+b','/items/a?q=a%2Bb','a+b'],['/?%71=first','/?q=first','first'],['/items/b?unread=%ZZ','/items/b','']]) {
      const page=await tab();try {
        await page.navigate(origin+raw);
        const actual=await page.evaluate(`({url:document.querySelector('[data-testid=url]').textContent,query:document.querySelector('[data-testid=query]').textContent,fragment:document.querySelector('[data-testid=fragment]').textContent,address:location.pathname+location.search})`);
        const {compareFrame}=await import('../comparison.mjs');compareFrame(actual,{url,query,fragment,address:url},raw);
        compareFrame(await page.evaluate("document.querySelector('[data-testid=url]').tagName"),'H3','URL heading');
        if(fragment==='heading')compareFrame(await page.evaluate("document.querySelector('[data-testid=conditional-heading]').tagName"),'H4','conditional heading');
        if(raw.startsWith('/missing'))compareFrame(await page.evaluate("document.querySelector('[data-testid=missing]').textContent"),'Missing','authored 404');
        compareFrame(server.documents.at(-1).status,raw.startsWith('/missing')?404:200,'document status');
        if(fragment){await page.call('Page.navigate',{url:origin+url+'#changed'});await page.evaluate('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))');compareFrame(await page.evaluate("document.querySelector('[data-testid=fragment]').textContent"),'changed','fragment update');}
      }finally{await page.close();}
    }
  });
},60000);
