import vm from 'node:vm';
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import {Node} from './saves-hostless.mjs';
import {compareFrame,comparisons} from './comparison.mjs';
import {documentFor,seeds,replyFor} from './routes-publication.mjs';
export async function compareRoute(p,site){
  assert.ok(!p.unavailable,'reference unavailable: '+p.unavailable);
  const table=JSON.parse(readFileSync(join(site,'routes.json'))),html=readFileSync(join(site,documentFor(table,p.scenario.entry).document),'utf8');
  const document={title:html.match(/<title>(.*?)<\/title>/)?.[1],createElement(tag){return new Node(tag,this)},activeElement:null};
  const root=document.body=new Node('body',document);document.currentScript={parentElement:root};
  const location=new URL('https://routes.invalid'+p.scenario.entry),events=new Map(),entries=[],fetches=[];let at=-1;
  const move=(value)=>{const url=new URL(value,location);location.href=url.href;};
  const history={get state(){return entries[at]?.state},replaceState(state,_,url){move(url);entries[at<0?at=0:at]={state,url:location.pathname+location.search};},pushState(state,_,url){move(url);entries.length=++at;entries.push({state,url:location.pathname+location.search});},go(delta){const index=at+delta;if(!entries[index])return;at=index;move(entries[at].url);queueMicrotask(()=>{for(const f of events.get('popstate')||[])f({state:entries[at].state});});}};
  const context=vm.createContext({document,location,history,console,crypto,URL,AbortController,DOMException,structuredClone,performance,setTimeout,clearTimeout,
    addEventListener(name,f){if(!events.has(name))events.set(name,[]);events.get(name).push(f)},
    fetch(url,options){fetches.push({url,options});return new Promise(()=>{});},
  });
  if(p.entry.refusal?.reason==='UnknownRoute'){compareFrame({status:documentFor(table,p.scenario.entry).status,scripts:(html.match(/<script/g)||[]).length},{status:p.entry.status,scripts:0},p.name+' stateless document');return 1;}
  vm.runInContext(html.split('<script>')[1].split('</script>')[0],context);
  const x=root.routeCheck;assert.ok(x,'emitted route hook');
  if(p.entry.refusal){compareFrame(x.entry,p.entry,p.name+' entry refusal');return 1;}
  const settle=async()=>{for(let n=0;n<6;n++)await Promise.resolve();};let frames=0;
  for(let i=0;i<p.expected.length;i++){
    if(i){const s=p.steps[i-1];
      if(s.op==='back'||s.op==='forward')history.go(s.op==='back'?-1:1);
      else if(s.op==='reply')x.reply(s.ticket,replyFor(s,p.expected[i]));
      else if(s.op==='land')root.exact.land();
      else if(s.op==='quiet'){}
      else if(s.op==='press')root.querySelector(`[data-testid=${s.id}]`).click();
      else if(s.op==='edit'){const n=root.querySelector('[data-testid=title]');n.value=s.value;n.dispatchEvent({type:'input'});}
      else if(s.op==='push'&&p.scenario.subject==='apps/notes')root.querySelector(`[data-testid=row-${s.url.split('/').at(-1)}]`).click();
      else if(s.op==='open'&&p.scenario.subject==='apps/notes')x.open(s.url);
      else if(s.url){const n=root.querySelector('[data-testid=destination]');n.value=s.url;n.dispatchEvent({type:'input'});root.querySelector(`[data-testid=${s.op==='replace'?'replaceTo':s.op}]`).click();}
      else root.querySelector(`[data-testid=${s.op}]`).click();
    }
    await settle();const f=x.frame();
    for(const key of ['heading','pending','failed','count'])f[key]=root.querySelector(`[data-testid=${key}]`)?.textContent??'';
    Object.assign(f,{title:document.title,value:root.querySelector('[data-testid=title]')?.value??'',visible:f.url.startsWith('/items/')?'item':f.url.startsWith('/about')?'about':f.url.startsWith('/notes/')?'note':'home',historyPosition:at,historyEntries:entries.length});
    if(p.expected[i].list){f.list=[1,2].map(id=>root.querySelector(`[data-testid=title-${id}]`)?.textContent??'');f.error=root.querySelector('[data-testid=error]')?.textContent??'';}
    compareFrame(f,p.expected[i],`${p.name} hostless step ${i}`);compareFrame(location.pathname+location.search,p.expected[i].url,`${p.name} address ${i}`);
    compareFrame(fetches.map(({url,options:o},n)=>({ticket:n+1,url,method:o.method,body:o.body||'',headers:o.headers,forced:o.cache==='reload'})),p.expected[i].requests,`${p.name} fetches ${i}`);
    compareFrame(fetches.flatMap(({options:o},n)=>o.signal.aborted?[n+1]:[]),p.expected[i].cancelled,`${p.name} aborts ${i}`);frames++;
  }
  return frames;
}
if(import.meta.main){const input=JSON.parse(readFileSync(process.argv[2])),start=performance.now();const frames=await comparisons(input.pages,p=>compareRoute(p,input.site),JSON.parse(readFileSync(new URL('./routes-disagreements.json',import.meta.url))));
  for(const [seed,name]of Object.entries(input.seedCases||seeds)){const p=input.pages.find(p=>p.name===name);assert.ok(p,seed);await compareRoute(p,input.site);await assert.rejects(()=>compareRoute(p,input.seeds[seed]),error=>error.comparison===true);console.info('hostless seed refused: '+seed);}
  console.info(JSON.stringify({hostless:input.pages.length,frames,ms:performance.now()-start}));
}
