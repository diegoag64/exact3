import assert from 'node:assert/strict';
import {mkdtempSync,rmSync,readFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {publication} from '../routes-publication.mjs';
import {siteFor} from '../routes-browser.mjs';
const settle=p=>p.evaluate('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))');
const once=(s,a,b)=>{assert.equal(s.split(a).length,2,'seed anchor '+a);return s.replace(a,b)};
const active=`[...document.querySelectorAll('[data-testid="'+id+'"]')].find(n=>!n.closest('[inert]'))`;
async function click(p,id){await p.evaluate(`(()=>{const id=${JSON.stringify(id)},n=${active};if(!n)throw Error('missing '+id);n.focus({preventScroll:true});n.click()})()`);await settle(p)}
async function traverse(p,n){await p.evaluate(`history.go(${n})`);await settle(p)}
async function read(p){return p.evaluate(`({url:location.pathname+location.search,tab:document.querySelector('[aria-selected=true]')?.dataset.testid?.slice(4),heading:[...document.querySelectorAll('[data-testid=heading]')].filter(n=>!n.closest('[inert]')).at(-1)?.textContent,entries:navigation.entries().length})`)}
// Every row is an input followed by URL, selected tab, visible heading, entry count.
export const table=JSON.parse(readFileSync(new URL('history-table.json',import.meta.url)));
export function historyTests({test,tab}){
 let temp,sites;
 async function fixture(){
  if(sites)return sites;temp=mkdtempSync(join(tmpdir(),'exact-history-'));
  const child=Bun.spawn(['cargo','test','-q','-p','exact-web-routes-check','routed_history_fixture_publishes'],{env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_HISTORY_CASES:temp},stdout:'inherit',stderr:'inherit'});
  assert.equal(await child.exited,0);sites={dev:join(temp,'dev'),release:join(temp,'release'),window:join(temp,'window')};return sites;
 }
 async function run(check,mutate=s=>s,mode='dev',cache=false){
  const sites=await fixture(),base=publication(sites[mode]);
  await siteFor((req,res)=>{if(req.url==='/__outside')return base.handler(req,res);const row=JSON.parse(readFileSync(join(sites[mode],'routes.json'))).find(r=>r.url===req.url)||{document:'index.html'};res.setHeader('Content-Type','text/html');res.end(mutate(readFileSync(join(sites[mode],row.document),'utf8')))},async origin=>{
   const p=await tab({cache});try{await p.navigate(origin+'/');await settle(p);await check(p,origin)}finally{await p.close()}
  });
 }
 const awaited=JSON.parse(readFileSync(new URL('history-awaited.json',import.meta.url)));
 function acceptance(name,check,mode='dev'){test('routed history '+name,async()=>{try{if(awaited.includes(name)){await assert.rejects(()=>run(check,s=>s,mode),e=>{if(name==='global-focus'){console.info('GLOBAL_FOCUS_REFUSAL='+e.message);return e.code==='ERR_ASSERTION'&&e.message.includes('global row key')}return e.code==='ERR_ASSERTION'});console.info('HISTORY_AWAITED='+name)}else await run(check,s=>s,mode)}finally{if(temp){rmSync(temp,{recursive:true,force:true});temp=sites=null}}},120000)}
 async function histories(p,origin){
  for(const reload of [false,true])for(const [name,steps]of table){
   await p.call('Emulation.setDeviceMetricsOverride',{width:reload?1280:375,height:800,deviceScaleFactor:1,mobile:false});
   await p.navigate(origin+'/');await settle(p);const base=(await read(p)).entries-1;
   for(const [input,url,tab,heading,entries]of steps){
    typeof input==='number'?await traverse(p,input):await click(p,input);
    if(reload){await p.reload();await settle(p)}
    const f=await read(p);f.entries-=base;if(JSON.stringify(f)!==JSON.stringify({url,tab,heading,entries}))console.info('HISTORY_ERRORS='+JSON.stringify(p.errors()));assert.deepEqual(f,{url,tab,heading,entries},name+' '+input+' reload='+reload);assert.deepEqual(p.errors(),[],'no browser exception');
   }
  }

 }
 acceptance('history',histories);
 test('routed history restores a real back-forward cache entry',async()=>{
  try{await run(async(p,origin)=>{
   await click(p,'tab-search');
  await p.evaluate('self.historyDocument=crypto.randomUUID();self.restored=false;addEventListener("pageshow",e=>{if(e.persisted)self.restored=true});');
  const token=await p.evaluate('historyDocument');await p.navigate(origin+'/__outside');await traverse(p,-1);
  assert.equal(await p.evaluate('self.historyDocument'),token,'back-forward cache retains document');
  assert.equal(await p.evaluate('self.restored'),true,'real persisted pageshow');
   assert.deepEqual(await read(p),{url:'/search',tab:'search',heading:'search',entries:3});
  },s=>s,'dev',true)}finally{if(temp){rmSync(temp,{recursive:true,force:true});temp=sites=null}}
 },120000);

 test('routed history rejects a mismatched selected tab',async()=>{
  try{await assert.rejects(()=>run(histories,s=>once(s,'tab:state.router.tab','tab:nav.tabs[0][0]')),e=>e.code==='ERR_ASSERTION');console.info('HISTORY_SEED_REFUSED=selected tab')}finally{if(temp){rmSync(temp,{recursive:true,force:true});temp=sites=null}}
 },120000);
 async function focus(p){
  await click(p,'tab-search');await click(p,'push-product');await p.evaluate(`const id='push-collection';(${active}).focus({preventScroll:true})`);await traverse(p,-1);
  assert.equal(await p.evaluate('document.activeElement.dataset.testid'),'push-product','restore opener by node key');
  await traverse(p,1);assert.equal(await p.evaluate('document.activeElement.dataset.testid'),'push-collection','Forward restores a surviving logical key in a recreated visit');await click(p,'remove');await traverse(p,-1);
  assert.deepEqual(await p.evaluate('({id:document.activeElement.dataset.testid,text:document.activeElement.textContent})'),{id:'heading',text:'search'},'missing opener falls back to route heading');
 }
 acceptance('focus',focus);
 async function globalFocus(p){await click(p,'push-product');await p.evaluate(`document.querySelector('[data-testid=global-3]').focus({preventScroll:true})`);await traverse(p,-1);await traverse(p,1);assert.equal(await p.evaluate('document.activeElement.dataset.testid'),'global-3','a global row key is independent of a recreated route visit')}
 acceptance('global-focus',globalFocus);
 test('routed history focus refuses missing restoration and hidden targets',async()=>{
  try{
   await assert.rejects(()=>run(focus,s=>once(s,'node?.focus({preventScroll:true});','void node;')),e=>e.code==='ERR_ASSERTION');
   for(const attribute of ['hidden','inert','aria-hidden'])await run(async p=>{
    await click(p,'tab-search');await click(p,'push-product');
    await p.evaluate(`(()=>{const n=[...document.querySelectorAll('[data-testid=heading]')].find(n=>n.textContent==='search').parentElement.querySelector('[data-testid=push-product]');n.setAttribute('${attribute}','true')})()`);
    await traverse(p,-1);assert.equal(await p.evaluate('document.activeElement.dataset.testid'),'heading','hidden opener gets heading');
   });
   await assert.rejects(()=>run(globalFocus,s=>once(once(s,'frame!==null&&visit!==undefined','visit!==undefined'),'p[0]===frame&&','')),e=>e.code==='ERR_ASSERTION');
   await run(focus,s=>s,'release');console.info('HISTORY_SEED_REFUSED=focus restoration');
  }finally{if(temp){rmSync(temp,{recursive:true,force:true});temp=sites=null}}
 },120000);
 async function offsets(p){return p.evaluate(`(()=>{const find=id=>[...document.querySelectorAll('[data-testid='+id+']')].find(n=>!n.closest('[inert]'));return {window:[scrollX,scrollY],own:[find('scroller').scrollLeft,find('scroller').scrollTop],list:find('list-scroller').scrollTop}})()`)}
 async function scroll(p){
  await p.evaluate(`scrollTo(90,420);document.querySelector('[data-testid=scroller]').scrollTop=230;document.querySelector('[data-testid=scroller]').scrollLeft=70;document.querySelector('[data-testid=list-scroller]').scrollTop=160`);
  assert.deepEqual(await offsets(p),{window:[90,420],own:[70,230],list:160},'scroll fixture accepts all offsets');
  await click(p,'push-product');assert.deepEqual(await offsets(p),{window:[0,0],own:[0,0],list:0},'new navigation begins at top');
  await p.evaluate(`const active=id=>[...document.querySelectorAll('[data-testid='+id+']')].find(n=>!n.closest('[inert]'));scrollTo(30,310);active('scroller').scrollTop=410;active('list-scroller').scrollTop=250;`);
  await traverse(p,-1);assert.deepEqual(await offsets(p),{window:[90,420],own:[70,230],list:160},'Back restores independent entry offsets after layout');
  await traverse(p,1);assert.deepEqual(await offsets(p),{window:[30,310],own:[0,410],list:250},'Forward restores a recreated visit by entry keys');
  await p.reload();await settle(p);assert.deepEqual(await offsets(p),{window:[30,310],own:[0,410],list:250},'reload restores entry offsets');
 }
 acceptance('scroll',scroll);
 async function windowScroll(p){
  await p.evaluate('scrollTo(90,420)');await click(p,'push-product');assert.deepEqual(await p.evaluate('[scrollX,scrollY]'),[0,0],'a new navigation starts the document at the top');
  await p.evaluate('scrollTo(40,310)');await traverse(p,-1);assert.deepEqual(await p.evaluate('[scrollX,scrollY]'),[90,420],'native window Back keeps its entry offset');await traverse(p,1);assert.deepEqual(await p.evaluate('[scrollX,scrollY]'),[40,310],'native window Forward keeps its entry offset');await p.reload();await settle(p);assert.deepEqual(await p.evaluate('[scrollX,scrollY]'),[40,310],'native window reload keeps its entry offset');
 }
 acceptance('window-scroll',windowScroll,'window');
 test('routed history refuses a missing document navigation reset',async()=>{
  try{await assert.rejects(()=>run(windowScroll,s=>once(s,"if(published&&changed&&!traversing&&!target)scrollTo({left:0,top:0,behavior:'instant'});",''),'window'),e=>e.code==='ERR_ASSERTION')}finally{if(temp){rmSync(temp,{recursive:true,force:true});temp=sites=null}}
 },120000);
 async function lateScroll(p){
  await p.evaluate(`document.querySelector('[data-testid=scroller]').scrollTop=230`);await click(p,'push-product');await click(p,'shrink');await traverse(p,-1);
  assert.equal((await offsets(p)).own[1],0,'short pending content cannot reach saved offset');
  await click(p,'expand');await settle(p);assert.equal((await offsets(p)).own[1],230,'restore once later content has its extent');
 }
 acceptance('late-scroll',lateScroll);
 acceptance('late-scroll-release',lateScroll,'release');
 test('routed history scroll restoration rejects lost offsets and late stale restores',async()=>{
  try{
   await assert.rejects(()=>run(lateScroll,s=>once(s,'function routeScrollRestore(restore){','function routeScrollRestore(restore){return;')),
    e=>e.code==='ERR_ASSERTION'&&e.message.split('\n',1)[0]==='restore once later content has its extent');
   await run(scroll,s=>s,'release');
   async function supersedingTab(p){
    await p.evaluate('scrollTo(0,420)');await click(p,'push-product');
    await p.evaluate(`const native=window.scrollTo;window.resetWrites=[];window.scrollTo=options=>{resetWrites.push([options.left,options.top]);native.call(window,options);};
      const after=e=>{if(e.navigationType==='traverse'){navigation.removeEventListener('currententrychange',after);document.querySelector('[data-testid=tab-cart]').click()}};
      navigation.addEventListener('currententrychange',after);history.back();`);
    await settle(p);
    assert.equal(await p.evaluate('location.pathname'),'/cart','the authored tab supersedes the traversal');
    assert.equal(await p.evaluate('scrollY'),0,'the superseding tab settles at the top');
    assert.deepEqual(await p.evaluate('[location.pathname,resetWrites]'),['/cart',[[0,0]]],
      'only the later navigation writes the window while the browser restores the traversal');
   }
   for(const mode of ['dev','release']){
    await run(supersedingTab,s=>s,mode);
    await assert.rejects(()=>run(supersedingTab,s=>once(s,'if(changed&&!traversing&&!target)routeScrollRestore(!published);',
     "if(changed&&!traversing&&!target){if(published)scrollTo({left:0,top:0,behavior:'instant'});else routeScrollRestore(true);}"),mode),
     e=>e.code==='ERR_ASSERTION'&&e.message.split('\n',1)[0]==='the superseding tab settles at the top');
   }
   console.info('HISTORY_SEED_REFUSED=scroll restoration and superseding tab');
  }finally{if(temp){rmSync(temp,{recursive:true,force:true});temp=sites=null}}
 },120000);
 // R is retained rows on another tab. One traversal has one turn, at most 64 binding
 // visits, 64 DOM writes and 256 active-tree visits, independent of R (0 or 1,024).
 const failures=r=>r.turns!==1||r.bindings>64||r.writes>64||r.visits>256;
 const count=s=>once(once(s,'function visit(node){if(node.inert', 'function visit(node){r.historyVisits=(r.historyVisits||0)+1;if(node.inert'),'function routeHeading(node=r,within=false){','function routeHeading(node=r,within=false){r.historyVisits=(r.historyVisits||0)+1;');
 async function traversalWork(p,n){
  if(n){await click(p,'load');await click(p,'tab-cart')}
  await click(p,'tab-search');await click(p,'push-product');
  assert.equal(await p.evaluate(`document.querySelectorAll('[data-testid=retained]').length`),n,'retained rows are mounted');
  assert.equal(await p.evaluate(`document.body.historyVisits=0;document.querySelector('[data-testid=expand]').click();document.body.historyVisits`),0,'an unrelated action never captures route scrollers');
  await p.evaluate(`(()=>{globalThis.historyDOM=0;new MutationObserver(rows=>historyDOM+=rows.length).observe(document.body,{subtree:true,attributes:true,childList:true,characterData:true});for(const key of ['scrollTop','scrollLeft']){const d=Object.getOwnPropertyDescriptor(Element.prototype,key);Object.defineProperty(Element.prototype,key,{...d,set(v){historyDOM++;d.set.call(this,v)}})}const elementScroll=Element.prototype.scrollTo;Element.prototype.scrollTo=function(...args){historyDOM++;elementScroll.apply(this,args)};const scroll=scrollTo;globalThis.scrollTo=(...args)=>{historyDOM++;scroll(...args)};})()`);
  const start=performance.now();
  await p.evaluate(`document.body.turnWork.turns=0;document.body.turnWork.bindings=0;document.body.historyVisits=0;historyDOM=0;history.back()`);await settle(p);
  return {...await p.evaluate(`({turns:document.body.turnWork.turns,bindings:document.body.turnWork.bindings,writes:historyDOM,visits:document.body.historyVisits})`),rows:n,ms:performance.now()-start};
 }
 test('routed history traversal work is independent of rows on other tabs',async()=>{
  try{
   const results=[];for(const n of [0,1024])await run(async p=>results.push(await traversalWork(p,n)),count);
   console.info('HISTORY_WORK='+JSON.stringify(results));assert.deepEqual(results.filter(failures),[]);
   const extra=s=>count(once(s,'function routeScrollers(){',`function routeScrollers(){for(const row of r.querySelectorAll('[data-testid=retained]')){row.getAttribute('data-k');$work.bindings++;}`));
   const excess=[];for(const n of [0,1024])await run(async p=>excess.push(await traversalWork(p,n)),extra);
   assert.equal(excess.filter(failures).length,1,'the same law refuses visiting retained rows');
   const repeated=[];await run(async p=>repeated.push(await traversalWork(p,0)),s=>count(once(s,'traversing=true;turn(()=>{','traversing=true;turn(()=>{});turn(()=>{')));
   assert.equal(repeated.filter(failures).length,1,'the same law refuses a second turn');
   await assert.rejects(()=>run(async p=>traversalWork(p,1024),s=>count(once(s,'function turn(body){','function turn(body){routeCapture();'))),e=>e.code==='ERR_ASSERTION','capturing on an unrelated action is refused');
   console.info('HISTORY_WORK_SEEDS='+JSON.stringify({excess,repeated}));
  }finally{if(temp){rmSync(temp,{recursive:true,force:true});temp=sites=null}}
 },120000);

}
