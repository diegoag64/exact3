import {tabStopTests} from "./tab-stops.mjs";
import {historyCommitTests} from './history-commits.mjs';
import {historyTests} from './history.mjs';
import {linksTests} from './links.mjs';
import {coldStackTests} from './cold-stack.mjs';
import {coveringTests} from './covering.mjs';
import {forwardFallbackTests} from './forward-fallback.mjs';
import {sameAddressFocusTests} from './same-address-focus.mjs';
import {test, beforeAll, afterAll} from 'bun:test';
import {cdpBrowser} from '../../../tools/browser/launch.mjs';
import {fixtureDeadlineMs} from '../support/browser.mjs';
import {emittedTests} from '../routes-publication.mjs';import {keyboardTests} from '../keyboard-browser.mjs';
let browser, cacheBrowser, receive;
const listeners=new Set(),errors=new Map(),network=new Map();
function call(method,params={},sessionId) {
  return browser.cdp.send(method,params,sessionId,fixtureDeadlineMs);
}
function event(method,sessionId) {
  return new Promise((resolve,reject)=>{
    const timer=setTimeout(()=>{listeners.delete(listener);reject(Error(`${method} deadline`));},fixtureDeadlineMs);
    const listener=m=>{if(m.method===method&&m.sessionId===sessionId){clearTimeout(timer);listeners.delete(listener);resolve(m.params);}};listeners.add(listener);
  });
}
beforeAll(async()=>{
  browser=await cdpBrowser();
  receive=m=>{
    const net=network.get(m.sessionId);if(net){
      if(m.method==='Page.frameNavigated'&&!m.params.frame.parentId)net.loader=m.params.frame.loaderId;
      if(m.method==='Network.requestWillBeSent'){const ticket=/\/__work\/(\d+)$/.exec(m.params.request.url)?.[1];if(ticket)net.requests.set(m.params.requestId,{ticket:Number(ticket),loader:m.params.loaderId});}
      if(m.method==='Network.loadingFailed'&&m.params.canceled){const request=net.requests.get(m.params.requestId);if(request)net.cancelled.push(request);}
    }
    if(m.method==='Runtime.exceptionThrown'){if(!errors.has(m.sessionId))errors.set(m.sessionId,[]);errors.get(m.sessionId).push(m.params);}
    for(const listener of listeners)listener(m);
  };
  browser.cdp.listeners.push(receive);
},fixtureDeadlineMs);
afterAll(async()=>{
  for(const carrier of [browser,cacheBrowser])if(carrier){carrier.cdp.listeners.splice(carrier.cdp.listeners.indexOf(receive),1);await carrier.close();}
},fixtureDeadlineMs);

async function tab({cache=false,viewport=false}={}) {
  if(cache&&!cacheBrowser){cacheBrowser=await cdpBrowser({needs:['bfcache']});cacheBrowser.cdp.listeners.push(receive);}
  const carrier=cache?cacheBrowser:browser;
  const {targetId,sessionId}=await carrier.page();
  const send=(method,params)=>carrier.cdp.send(method,params,sessionId,fixtureDeadlineMs);
  network.set(sessionId,{requests:new Map(),cancelled:[],loader:null});await send('Network.enable');await send('Page.enable');await send('Runtime.enable');
  if(viewport)await send('Emulation.setDeviceMetricsOverride',{width:375,height:800,deviceScaleFactor:1,mobile:false});
  return {sessionId,call:send,aborts:()=>{const n=network.get(sessionId);return n.cancelled.filter(r=>r.loader===n.loader).map(r=>r.ticket);},errors:()=>errors.get(sessionId)||[],
    async reload(){const loaded=event('Page.loadEventFired',sessionId);await send('Page.reload');await loaded;},
    async traverseDocument(n){const h=await send('Page.getNavigationHistory'),target=h.entries[h.currentIndex+n];if(!target)throw Error('unavailable document traversal');const navigated=event('Page.frameNavigated',sessionId);await send('Page.navigateToHistoryEntry',{entryId:target.id});await navigated;},
    async navigate(url,push=false){const loaded=event('Page.loadEventFired',sessionId);if(push)await send('Runtime.evaluate',{expression:`navigation.navigate(${JSON.stringify(url)},{history:'push'});void 0`});else await send('Page.navigate',{url});await loaded;},
    async evaluate(expression){const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;},
    close:()=>carrier.cdp.send('Target.closeTarget',{targetId}),
  };
}
historyCommitTests({test,tab,afterAll});
historyTests({test,tab});linksTests({test,tab});emittedTests({test,tab});keyboardTests({test,tab});
coldStackTests({test,tab,afterAll});
coveringTests({test,tab,afterAll});
forwardFallbackTests({test,tab,afterAll});
sameAddressFocusTests({test,tab,afterAll});
tabStopTests({test,tab,afterAll});
for (const mode of ['release','development']) {
  test(`routed browser reload opens a fresh app with visit history/${mode}`,async()=>{
    const {browserReload} = await import('../routed-turn-differential/run.mjs');
    await browserReload(mode);
  }, 120_000);
}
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
