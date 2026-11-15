import {createServer} from 'node:http';
import assert from 'node:assert/strict';
import {compareFrame} from './comparison.mjs';
import {naiveCarrier, variants} from './routes-hostless.mjs';

export async function routePayload(request) {
  const command=process.env.EXACT_ROUTES_BINARY?[process.env.EXACT_ROUTES_BINARY,'routes_payload','--ignored','--exact','--nocapture']:
    ['cargo','test','-q','-p','exact-web-routes-check','--test','routes','routes_payload','--','--ignored','--exact','--nocapture'];
  const child=Bun.spawn(command,{cwd:new URL('../..',import.meta.url).pathname,env:{...process.env,EXACT_WEB_ROUTES_REQUEST:JSON.stringify(request)},stdout:'pipe',stderr:'pipe'});
  const [output,error]=await Promise.all([new Response(child.stdout).text(),new Response(child.stderr).text()]);
  assert.equal(await child.exited,0,error);const line=output.split('\n').find(s=>s.startsWith('ROUTES_JSON='));
  assert.ok(line,'engine payload');return JSON.parse(line.slice(12));
}
export async function siteFor(handler,run) {
  const server=createServer(handler);await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
  try{return await run(`http://127.0.0.1:${server.address().port}`);}finally{server.closeAllConnections();await new Promise(resolve=>server.close(resolve));}
}
export const browserFacts=`({focus:document.activeElement?.dataset.testid??null,scroll:[scrollX,scrollY],title:document.title,historyLength:history.length,historyState:history.state,address:location.pathname+location.search})`;
async function click(page,selector) {
  const point=await page.evaluate(`(()=>{const n=document.querySelector(${JSON.stringify(selector)});n.scrollIntoView({block:"nearest"});const r=n.getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}})()`);
  await page.call('Input.dispatchMouseEvent',{type:'mousePressed',...point,button:'left',clickCount:1});
  await page.call('Input.dispatchMouseEvent',{type:'mouseReleased',...point,button:'left',clickCount:1});
}
// The carrier runs as page code and receives real pointer input. Engine records
// stay outside the page: they cannot supply a URL, request or rendered value.
async function browserCarrier(p,variant,tab) {
  const received=[], documents=[];const cold=naiveCarrier({...p,steps:[]},variant)[0].entry;
  return siteFor((req,res)=>{
    if(req.url==='/work') {
      const chunks=[];req.on('data',b=>chunks.push(b));req.on('end',()=>{
        received.push({method:req.method,headers:[['Accept',req.headers.accept],...(req.method==='PATCH'?[['Content-Type',req.headers['content-type']]]:[])],body:Buffer.concat(chunks).toString()});res.end('{}');
      });return;
    }
    const body=cold.refusal?JSON.stringify(cold.refusal):'<title>Routes carrier</title><body></body>';documents.push({status:cold.status,body});res.statusCode=cold.status;res.setHeader('Content-Type','text/html');res.end(body);
  },async origin=>{
    const page=await tab();try{
      await page.navigate(origin+p.scenario.entry);
      compareFrame(documents[0].status,p.entry.status,`Chrome ${p.name} entry status`);
      if(p.entry.refusal)compareFrame(JSON.parse(await page.evaluate('document.body.innerText')),p.entry.refusal,`Chrome ${p.name} refusal body`);
      await page.evaluate(`(()=>{
        const payload=${JSON.stringify({scenario:p.scenario,steps:p.steps})}, variant=${JSON.stringify(variant)};
        const carrier=${naiveCarrier.toString()};let at=0,sent=0;self.routeDocument=crypto.randomUUID();self.observed=[];
        async function draw(){
          const previous=self.frame,f=carrier({...payload,steps:payload.steps.slice(0,at)},variant).at(-1),step=payload.steps[at-1];
          if(!previous)history.replaceState({visit:f.visit},'',f.url);
          else if(step?.op==='forward'||f.visits?.length<previous.visits?.length) {
            const delta=step?.op==='forward'?1:f.visits.length-previous.visits.length;
            await new Promise(resolve=>{addEventListener('popstate',resolve,{once:true});history.go(delta);});history.replaceState({visit:f.visit},'',f.url);
          }else if(f.url!==previous.url||f.visit!==previous.visit){if(f.visit===previous.visit)history.replaceState({visit:f.visit},'',f.url);else history.pushState({visit:f.visit},'',f.url);}
          self.frame=f;if(f.title)document.title=f.title;
          document.body.replaceChildren();
          const screen=document.createElement('section');screen.dataset.route=f.visible??'';screen.textContent=f.visible??JSON.stringify(f.entry);document.body.append(screen);
          const input=document.createElement('input');input.dataset.testid='value';input.value=f.value??'';input.oninput=()=>{if(payload.steps[at]?.op==='edit')payload.steps[at].value=input.value;};screen.append(input);
          const button=document.createElement('button');button.dataset.testid='step';button.textContent='Next';button.onclick=async()=>{at++;await draw();self.ready=at;};document.body.append(button);
          const end=document.createElement('div');end.style.height='1800px';end.textContent='End';document.body.append(end);
          for(const w of (f.requests??[]).slice(sent)){fetch('/work',{method:w.method,headers:w.headers,...(w.method!=='GET'?{body:w.body}:{})});}sent=f.requests?.length??sent;
          self.at=at;
        }return draw();
      })()`);
      const frames=[],facts=[],native=[];let position=0,base;
      const initialHistory=await page.call('Page.getNavigationHistory');base=initialHistory.currentIndex;
      for(let i=0;i<p.expected.length;i++) {
        if(i){if(p.steps[i-1]?.op==='edit'){await click(page,'input');await page.call('Input.insertText',{text:p.steps[i-1].value});}await click(page,'[data-testid=step]');await page.evaluate(`new Promise(resolve=>{const poll=()=>self.ready===${i}?resolve():requestAnimationFrame(poll);poll();})`);}
        await page.evaluate(`new Promise(resolve=>requestAnimationFrame(()=>resolve()))`);
        const actual=await page.evaluate(`(()=>{const f=structuredClone(frame),input=document.querySelector('input'),screen=document.querySelector('section'),r=screen.getBoundingClientRect();f.url=location.pathname+location.search;if('title' in f)f.title=document.title;if('value' in f)f.value=input.value;if('visible' in f)f.visible=document.elementFromPoint(r.x+2,r.y+2)?.closest('section')?.dataset.route??'';return f})()`);
        frames.push(actual);facts.push(await page.evaluate(browserFacts));
        const expected=p.expected[i],previous=p.expected[i-1],step=p.steps[i-1];
        if(!i)native.push(expected.url);
        else if(step?.op==='forward')position++;
        else if(expected.visits?.length<previous.visits?.length)position+=expected.visits.length-previous.visits.length;
        else if(expected.visit!==previous.visit){native.splice(++position);native.push(expected.url);}
        native[position]=expected.url;
        const h=await page.call('Page.getNavigationHistory');
        compareFrame({urls:h.entries.slice(base).map(e=>{const u=new URL(e.url);return u.pathname+u.search;}),position:h.currentIndex-base,state:await page.evaluate('history.state')},
          {urls:native,position,state:expected.visit===undefined?{}:{visit:expected.visit}},`Chrome ${p.name} history ${i}`);
      }
      const keys=p.observe,project=f=>keys.length?Object.fromEntries(keys.map(k=>[k,f[k]])):f;
      compareFrame(frames.map(project),p.expected.map(project),`Chrome ${p.name} ${variant||'honest'}`);
      const sent=frames.at(-1).requests??[];
      await page.evaluate(`Promise.allSettled([])`);
      for(let attempts=0;received.length<sent.length&&attempts<100;attempts++)await Bun.sleep(5);
      compareFrame(received,sent.map(({method,headers,body})=>({method,headers,body})),'Chrome server-received headers and bodies');
      return {frames:frames.length,facts};
    }finally{await page.close();}
  });
}
export function routesComparison({tab}) {return async scenario=>browserCarrier(await routePayload(scenario),'',tab);}
export function routesTests({test,tab}) {
  test('routes hourly carrier Chrome seeds use engine coordinates and real input',async()=>{
    const start=performance.now(),product=await routePayload('witnesses');let refused=0;
    for(const [variant,name] of Object.entries(variants)) {
      const p=product.find(p=>p.name===name);await browserCarrier(p,'',tab);
      let error;try{await browserCarrier(p,variant,tab);}catch(e){error=e;}
      assert.ok(error,`Chrome must refuse ${variant}`);assert.match(error.message,new RegExp(`Chrome ${name}`));refused++;
    }
    await browserCarrier(product.find(p=>p.name==='notes-draft'),'',tab);
    const pool=(await routePayload('programs')).filter(p=>!product.some(w=>w.name===p.name)),sample=[],failures=[];let seed=0x53a9;
    while(sample.length<4&&pool.length){seed=(Math.imul(seed,1664525)+1013904223)>>>0;sample.push(pool.splice(seed%pool.length,1)[0]);}
    for(const p of sample){try{await browserCarrier(p,'',tab);}catch(e){failures.push({coordinate:p.name,error:e.message.split('\n')[0]});}}
    console.info(JSON.stringify({chromeCarrierSeeds:refused,milliseconds:performance.now()-start,seed:'0x53a9',coordinates:product.length,sampledPrograms:sample.map(p=>p.name),honestNaiveFailures:failures}));
  },600000);
}
