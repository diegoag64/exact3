import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import {siteFor} from './routes-browser.mjs';
import {compareFrame} from './comparison.mjs';

export const seeds=Object.freeze({'dedupe-url':'repeated-push','replace-push':'replace-tail','reset-state':'counter-back','form-query':'plus','strip-reserved':'reserved','revive-request':'return-A-old-first','early-history':'refused-live','url-only-gates':'gate-delivery','queue-refresh':'closed-refresh','old-save-refresh':'newest-save','previous-screen':'overlay'});
export function documentFor(table,raw) {
  const path=raw.split(/[?#]/)[0];
  const redirect=table.find(row=>row.redirect&&row.pattern===raw);if(redirect)return redirect;
  for(const row of table) {
    let a;try{a=path.split('/').map(decodeURIComponent);}catch{continue;}const b=row.pattern.split('/');
    if(a.length===b.length&&b.every((s,i)=>s.startsWith(':')?!!a[i]:s===a[i]))return row;
  }
  return {document:'404.html',status:404};
}
export function publication(site,ordinary=false,select=documentFor) {
  const table=JSON.parse(readFileSync(join(site,'routes.json'))),received=[],held=new Map(),closed=[],documents=[];
  const handler=(req,res)=>{
    if(req.url.startsWith('/__work/')) {
      const ticket=Number(req.url.split('/')[2]),chunks=[];
      req.on('data',b=>chunks.push(b));req.on('end',()=>{received.push({ticket,method:req.method,body:Buffer.concat(chunks).toString(),headers:Object.entries(req.headers).filter(([k])=>['accept','content-type'].includes(k))});held.set(ticket,res);});
      res.on('close',()=>{if(!res.writableEnded)closed.push(ticket);});return;
    }
    const row=select(table,req.url);res.statusCode=row.status??200;documents.push({url:req.url,status:res.statusCode});
    if(row.redirect){res.setHeader('Location',row.redirect);res.end();return;}
    res.setHeader('Content-Type','text/html');let html=readFileSync(join(site,row.document),'utf8');
    // The ordinary-navigation reference uses the same documents and anchors.
    // Its capture listener prevents page listeners from intercepting the browser.
    if(ordinary)html=html.replace('<head>','<head><script>addEventListener("click",e=>{if(e.target.closest("a"))e.stopImmediatePropagation()},true)</script>');
    res.end(html);
  };
  return {handler,received,closed,documents,reply(step,expected){const res=held.get(step.ticket);if(!res||res.destroyed)return;const w=expected.requests.find(w=>w.ticket===step.ticket),id=w.url.split('/').at(-1);res.statusCode=step.status??200;res.end(JSON.stringify(id==='notes'?[{id:1,title:'One'},{id:2,title:'Two'}]:{id:/^[12]$/.test(id)?Number(id):id,title:'Answer '+step.ticket}));}};
}
const facts=`({focus:document.activeElement?.dataset.testid??null,scroll:[scrollX,scrollY]})`;
async function settle(page){await page.evaluate('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))');}
async function mouse(page,selector,{button='left',modifiers=0}={}) {
  const point=await page.evaluate(`(()=>{const n=document.querySelector(${JSON.stringify(selector)});if(!n)throw Error('missing '+${JSON.stringify(selector)});n.scrollIntoView({block:'nearest'});const r=n.getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}})()`);
  for(const type of ['mousePressed','mouseReleased'])await page.call('Input.dispatchMouseEvent',{type,...point,button,modifiers,clickCount:1});
}
async function snapshot(page) {
  return page.evaluate(`(()=>{const hook=document.body.routeCheck;if(!hook)throw Error('emitted router check hook missing');const f=hook.frame();for(const key of ['heading','pending','failed','count'])f[key]=document.querySelector('[data-testid='+key+']')?.textContent??'';f.value=document.querySelector('[data-testid=title]')?.value??'';f.title=document.title;f.address=location.pathname+location.search;const screen=document.querySelector('[data-testid=heading]');f.visible=screen?.textContent==='About'?'about':location.pathname.startsWith('/items/')?'item':location.pathname.startsWith('/notes/')?'note':'home';return f})()`);
}
async function movement(page,s,server,expected) {
  if(s.op==='reply'){server.reply(s,expected);await page.evaluate(`document.body.routeCheck.wait(${s.ticket})`);}
  else if(s.op==='back'||s.op==='forward'){const h=await page.call('Page.getNavigationHistory'),index=h.currentIndex+(s.op==='back'?-1:1);if(h.entries[index])await page.call('Page.navigateToHistoryEntry',{entryId:h.entries[index].id});}
  else if(s.op==='click')await mouse(page,s.selector,s);
  else if(s.op==='reload')await page.call('Page.reload');
  else if(s.op==='pagehide'||s.op==='pageshow')await page.evaluate(`dispatchEvent(new PageTransitionEvent(${JSON.stringify(s.op)},{persisted:${!!s.persisted}}))`);
  else if(s.op==='edit'){await mouse(page,'input');await page.call('Input.insertText',{text:s.value});}
  else if(['increment','save','refresh','next','replace','refused'].includes(s.op)&&!s.url)await mouse(page,`[data-testid=${s.op}]`);
  else await page.evaluate(`document.body.routeCheck.step(${JSON.stringify(s)})`);
  await settle(page);
}
export async function comparePublication(payload,site,tab,observe=[]) {
  assert.ok(!payload.unavailable,`reference unavailable: ${payload.unavailable}`);
  const server=publication(site);
  return siteFor(server.handler,async origin=>{
    const page=await tab();try {
      await page.call('Page.addScriptToEvaluateOnNewDocument',{source:`(()=>{const native=fetch;self.fetch=(url,options)=>{if(String(url).startsWith('https://')){self.requestNumber=(self.requestNumber||0)+1;url='/__work/'+self.requestNumber;}return native(url,options)}})()`});
      await page.navigate(origin+payload.scenario.entry);await settle(page);
      if(payload.entry.refusal){const actual=await page.evaluate('document.body.routeCheck?.entry');compareFrame(actual,payload.entry,payload.name+' entry refusal');return 1;}
      const base=(await page.call('Page.getNavigationHistory')).currentIndex;let frames=0;
      for(let i=0;i<payload.expected.length;i++) {
        const expected=payload.expected[i];if(i)await movement(page,payload.steps[i-1],server,expected);
        const actual=await snapshot(page);const keys=observe.length?observe:Object.keys(expected);
        compareFrame(Object.fromEntries(keys.map(k=>[k,actual[k]])),Object.fromEntries(keys.map(k=>[k,expected[k]])),`${payload.name} emitted step ${i}`);
        compareFrame(actual.address,expected.url,`${payload.name} address ${i}`);
        const h=await page.call('Page.getNavigationHistory');
        assert.equal(h.entries[h.currentIndex].url,origin+expected.url,`${payload.name} native URL ${i}`);
        assert.ok(h.currentIndex>=base,`${payload.name} history leaves publication`);
        const wanted=expected.requests;
        await page.evaluate('Promise.allSettled([])');
        for(let n=0;server.received.length<wanted.length&&n<100;n++)await Bun.sleep(5);
        compareFrame(server.received.map(({ticket,method,body})=>({ticket,method,body})),wanted.map(({ticket,method,body})=>({ticket,method,body})),`${payload.name} server received ${i}`);
        frames++;
      }
      return frames;
    }finally{await page.close();}
  });
}
export function emittedTests({test,tab}) {
  if(!process.env.EXACT_ROUTES_EMITTED)return;
  test('routes emitted publication compares every generated checkpoint',async()=>{
    const start=performance.now(),input=await Bun.file(process.env.EXACT_ROUTES_EMITTED).json(),failures=[];let frames=0;
    for(const p of input.pages)try{frames+=await comparePublication(p,input.site,tab);}catch(e){failures.push(`${p.scenario.entry} / ${p.name}: ${e.message}`);}
    console.info(JSON.stringify({publicationCoordinates:input.pages.length,frames,milliseconds:performance.now()-start}));
    assert.deepEqual(failures,[]);
  },600000);
  test('routes emitted seeds change the artifact and fail the same comparison',async()=>{
    const input=await Bun.file(process.env.EXACT_ROUTES_EMITTED).json();
    assert.ok(input.seeds,'build-time emitted seed publications are required');
    for(const [seed,name]of Object.entries(seeds)) {
      const p=input.pages.find(p=>p.name===name);assert.ok(p,`missing emitted seed witness ${name}`);
      await comparePublication(p,input.site,tab,p.observe);
      const mutant=input.seeds[seed];assert.ok(mutant,`missing emitted seed ${seed}`);
      assert.notEqual(readFileSync(join(mutant,'index.html'),'utf8'),readFileSync(join(input.site,'index.html'),'utf8'),`${seed} changes emitted router`);
      await assert.rejects(()=>comparePublication(p,mutant,tab,p.observe),new RegExp(name));
    }
  },600000);
  test('routes emitted same-document focus and scroll match ordinary Chrome navigation',async()=>{
    const input=await Bun.file(process.env.EXACT_ROUTES_EMITTED).json(),results=[];
    for(const ordinary of [false,true]) {
      const server=publication(input.site,ordinary);
      await siteFor(server.handler,async origin=>{const page=await tab();try{await page.navigate(origin+'/');await settle(page);await mouse(page,'[data-testid=item-link]');await settle(page);results.push(await page.evaluate(facts));}finally{await page.close();}});
    }
    compareFrame(results[0],results[1],'ordinary Chrome focus and scroll');
  },60000);
}
