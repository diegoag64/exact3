import {test, beforeAll, afterAll} from 'bun:test';
import {mkdtempSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {routesTests} from '../routes-browser.mjs';
let chrome, profile, socket, serial=0;
const pending=new Map(),listeners=new Set();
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
  chrome=Bun.spawn([executable,'--headless=new','--remote-debugging-port=0',`--user-data-dir=${profile}`,'--no-first-run','--disable-background-networking','about:blank'],{stdout:'ignore',stderr:'pipe'});
  const reader=chrome.stderr.getReader();let output='';
  while(!output.includes('DevTools listening on ')){const {done,value}=await reader.read();if(done)throw Error(output);output+=new TextDecoder().decode(value);}
  const endpoint=output.match(/DevTools listening on (ws:\/\/\S+)/)[1];
  (async()=>{while(!(await reader.read()).done){}})().catch(()=>{});
  socket=new WebSocket(endpoint);await new Promise((resolve,reject)=>{socket.onopen=resolve;socket.onerror=reject;});
  socket.onmessage=({data})=>{
    const m=JSON.parse(data);if(m.id){const p=pending.get(m.id);if(p){pending.delete(m.id);clearTimeout(p.timeout);m.error?p.reject(Error(JSON.stringify(m.error))):p.resolve(m.result);}}
    else for(const f of listeners)f(m);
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
  await send('Page.enable');await send('Runtime.enable');
  return {sessionId,call:send,
    async navigate(url){const loaded=event('Page.loadEventFired',sessionId);await send('Page.navigate',{url});await loaded;},
    async evaluate(expression){const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;},
    close:()=>call('Target.closeTarget',{targetId}),
  };
}
routesTests({test,tab});

if(process.env.EXACT_ROUTES_EMITTED)test('routes emitted cold pages match engine records',async()=>{
  const {siteFor}=await import('../routes-browser.mjs'),{compareFrame}=await import('../comparison.mjs');
  for(const p of await Bun.file(process.env.EXACT_ROUTES_EMITTED).json())await siteFor((req,res)=>{res.setHeader('Content-Type','text/html');res.end(p.html);},async origin=>{
    const page=await tab();try{
      await page.call('Page.addScriptToEvaluateOnNewDocument',{source:'self.fetch=()=>new Promise(()=>{});'});
      await page.navigate(origin+p.scenario.entry);
      const actual=await page.evaluate(`({url:location.pathname+location.search,title:document.title,heading:document.querySelector('[data-testid=heading]')?.textContent??'',value:document.querySelector('[data-testid=title]')?.value??''})`);
      const f=p.expected[0];compareFrame(actual,Object.fromEntries(Object.keys(actual).map(k=>[k,f[k]])),p.scenario.subject);
    }finally{await page.close();}
  });
},60000);
