import {beforeAll,afterAll,test,expect} from 'bun:test';
import {readFileSync,mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady,selectByTyping} from './support/browser.mjs';
let browser,server,temp,html,ranges,site,holdRegion;
const freshSnapshot='n._cancelled=false;n._observed=controlRead(n)}});',staleSnapshot='n._observed=controlRead(n)}});';
const seedFailures=[];
function once(s,a,b){const count=s.split(a).length-1;if(count!==1){seedFailures.push({anchor:a,count});throw Error('seed needs one anchor: '+a)}return s.replace(a,b)}
beforeAll(async()=>{
 temp=process.env.EXACT_CONTROL_REPAIRS_MAIN||mkdtempSync(resolve(tmpdir(),'exact-control-repairs-'));
 if(!process.env.EXACT_CONTROL_REPAIRS_MAIN){const child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','native_control_repairs'],{env:{...process.env,EXACT_CONTROL_REPAIRS:temp},stdout:'inherit',stderr:'inherit'});expect(await child.exited).toBe(0)}
 ranges=JSON.parse(readFileSync(resolve(temp,'range-oracle.json'),'utf8'));
 server=Bun.serve({port:0,fetch:async request=>{
  const path=new URL(request.url).pathname;
  if(site&&path.startsWith('/regions/')){
   const asset=Bun.file(resolve(site,'.'+path));
   await holdRegion?.();
   return new Response(asset);
  }
  return new Response(html,{headers:{'content-type':'text/html'}});
 }});
 browser=await cdpBrowser();
},120000);
afterAll(async()=>{await browser?.close();server?.stop(true);if(temp&&!process.env.EXACT_CONTROL_REPAIRS_MAIN)rmSync(temp,{recursive:true,force:true});expect(seedFailures).toEqual([])});
async function page(name,mode,check,mutate=s=>s){
 site=name.startsWith('retire-')?resolve(temp,`${name}-${mode}`):null;
 html=mutate(readFileSync(resolve(temp,`${name}-${mode}.html`),'utf8'));
 const {targetId,sessionId}=await browser.page(),send=(m,p={})=>browser.cdp.send(m,p,sessionId);
 const e=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value};
 try{await send('Page.enable');await send('Page.addScriptToEvaluateOnNewDocument',{source:"globalThis.pageErrors=[];addEventListener('error',e=>pageErrors.push(e.message));"});await send('Page.navigate',{url:server.url.href});await fixtureReady({evaluate:e},name,`document.readyState==='complete'`);const result=await check(e,send);expect(await e('pageErrors')).toEqual([]);return result}finally{const errors=await e('pageErrors');if(errors?.length)seedFailures.push({name,mode,errors});await browser.cdp.send('Target.closeTarget',{targetId})}
}
async function key(send,key,code,number){await send('Input.dispatchKeyEvent',{type:'keyDown',key,code,windowsVirtualKeyCode:number});await send('Input.dispatchKeyEvent',{type:'keyUp',key,code,windowsVirtualKeyCode:number})}
async function point(e,selector='input',fraction=.5){return e(`(()=>{const b=document.querySelector('${selector}').getBoundingClientRect();return {x:b.x+8+(b.width-16)*${fraction},y:b.y+b.height/2}})()`)}
async function click(e,send,selector='input'){const p=await point(e,selector);for(const type of ['mousePressed','mouseReleased'])await send('Input.dispatchMouseEvent',{type,...p,button:'left',clickCount:1})}
async function pressReader(e,send){await click(e,send);expect(await e(`({checked:document.querySelector('input').checked,model:document.querySelector('[data-testid=accepted]').textContent,count:document.querySelector('[data-testid=count]').textContent})`)).toEqual({checked:true,model:'true',count:'1'});await e(`document.querySelector('input').focus()`);await key(send,' ','Space',32);expect(await e(`({checked:document.querySelector('input').checked,model:document.querySelector('[data-testid=accepted]').textContent,count:document.querySelector('[data-testid=count]').textContent})`)).toEqual({checked:false,model:'false',count:'2'})}
for(const mode of ['release','development'])for(const kind of ['checkbox','switch'])for(const reader of ['input','change'])test(`${mode} press beside ${reader} on ${kind} retains the native toggle`,()=>page(`press-${kind}-${reader}`,mode,pressReader));

for(const mode of ['release','development'])test(`${mode} premature click repair fails the native toggle check`,async()=>{await expect(page('press-checkbox-input',mode,pressReader,s=>once(s,"const pending=kind==='click'&&n._controlReader;",'const pending=false;'))).rejects.toThrow('checked')});
async function cancelGesture(kind,e,send){
 const selector=kind==='select'?'select':'input';
 await e(`globalThis.cancelEvents=[];for(const type of ['input','change','keydown','pointercancel'])document.querySelector('${selector}').addEventListener(type,e=>cancelEvents.push([e.type,e.key,e.target.value]))`);
 if(kind==='select'){await e(`(()=>{const n=document.querySelector('select');n.focus();n.value='c';n.dispatchEvent(new Event('input'));n.addEventListener('keydown',e=>{if(e.key==='Escape')n.value='b'})})()`)}else{await send('Emulation.setTouchEmulationEnabled',{enabled:true,maxTouchPoints:1});await send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[await point(e,'input',.2)]});await send('Input.dispatchTouchEvent',{type:'touchMove',touchPoints:[await point(e,'input',.8)]})}
 await e(`globalThis.cancelWork={repairs:0,reads:0,turns:0};globalThis.cancelStart=performance.now()`);
 console.info('CANCEL_BEFORE_'+kind+'='+JSON.stringify(await e(`({events:cancelEvents,value:document.querySelector('${selector}').value,observation:document.querySelector('${selector}')._observed,model:document.querySelector('[data-testid=accepted]').textContent})`)));
 if(kind==='select')await key(send,'Escape','Escape',27);else await send('Input.dispatchTouchEvent',{type:'touchCancel',touchPoints:[]});
 await e(`new Promise(done=>setTimeout(done,0))`);
 const r=await e(`({events:cancelEvents,value:document.querySelector('${selector}').value,observation:document.querySelector('${selector}')._observed,model:document.querySelector('[data-testid=accepted]').textContent})`);
 console.info('CANCEL_AFTER_'+kind+'='+JSON.stringify(r));
 expect(r.events.some(e=>e[0]==='input')).toBe(true);expect(r.events.some(e=>e[0]==='change')).toBe(false);if(kind==='range')expect(r.events.filter(e=>e[0]==='pointercancel').length).toBe(1);
 expect(r.observation).toBeNull();expect(r.value).toBe(r.model);return e(`({...cancelWork,ms:performance.now()-cancelStart})`);
}
for(const mode of ['release','development'])for(const kind of ['range','select'])test(`${mode} cancelled ${kind} immediately drops its observation and paints the model`,()=>page(`cancel-${kind}`,mode,(e,send)=>cancelGesture(kind,e,send)));

for(const mode of ['release','development'])for(const kind of ['range','select'])test(`${mode} missing ${kind} cancellation fails immediate observation cleanup`,async()=>{await expect(page(`cancel-${kind}`,mode,(e,send)=>cancelGesture(kind,e,send),s=>once(s,"n._observed=null;n._activation=null;setTimeout","n._activation=null;setTimeout"))).rejects.toThrow('toBeNull')});

function cancelProbe(s,excess=false){s=once(s,'function controlRepair(n){','function controlRepair(n){if(globalThis.cancelWork)cancelWork.repairs++;');s=once(s,'function controlRead(n){','function controlRead(n){if(globalThis.cancelWork)cancelWork.reads++;');s=once(s,'function turn(body){','function turn(body){if(globalThis.cancelWork)cancelWork.turns++;');if(excess)s=once(s,'const cancel=()=>{','const cancel=()=>{if(r.contains(n))controlRepair(n);');return s}
function cancelWorkFails(r){return r.repairs!==1||r.reads!==0||r.turns!==0}
for(const mode of ['release','development'])for(const kind of ['range','select'])test(`${mode} ${kind} cancel costs one repair and no read or turn beside 8 and 64 controls`,async()=>{for(const n of [8,64]){const r=await page(`cancel-${kind}-${n}`,mode,(e,send)=>cancelGesture(kind,e,send),s=>cancelProbe(s));expect(cancelWorkFails(r),JSON.stringify(r)).toBe(false);console.info(`CANCEL_WORK_${mode}_${kind}_${n}=`+JSON.stringify(r));const seed=await page(`cancel-${kind}-${n}`,mode,(e,send)=>cancelGesture(kind,e,send),s=>cancelProbe(s,true));expect(cancelWorkFails(seed)).toBe(true)}});

async function lateChange(e,send,kind){
 const selector=kind==='range'?'input':'select',initial=kind==='range'?'2':'b';
 await e(`(()=>{
   const n=document.querySelector('${selector}');
   n.focus();
   globalThis.lateChanges=0;
   n.addEventListener('${kind==='range'?'pointercancel':'keydown'}',e=>{
     if(e.type==='keydown'&&e.key!=='Escape')return;
     lateChanges++;
     n.dispatchEvent(new Event('change'));
   });
 })()`);
 if(kind==='range'){
  await send('Emulation.setTouchEmulationEnabled',{enabled:true,maxTouchPoints:1});
  await send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[await point(e,selector,.2)]});
  await send('Input.dispatchTouchEvent',{type:'touchMove',touchPoints:[await point(e,selector,.8)]});
 }else await e(`const n=document.querySelector('select');n.value='c';n.dispatchEvent(new Event('input'))`);
 expect(await e(`String(document.querySelector('${selector}')._observed?.value)`)).not.toBe('undefined');
 const read=()=>e(`({
   model:document.querySelector('[data-testid=accepted]').textContent,
   edits:Number(document.querySelector('[data-testid=edits]').textContent),
   value:document.querySelector('${selector}').value
 })`);
 expect(await read()).toMatchObject({model:initial,edits:0});
 await e('globalThis.cancelWork={repairs:0,reads:0,turns:0};globalThis.cancelStart=performance.now()');
 if(kind==='range')await send('Input.dispatchTouchEvent',{type:'touchCancel',touchPoints:[]});
 else await key(send,'Escape','Escape',27);
 await e('new Promise(done=>setTimeout(done,0))');
 expect(await e('lateChanges')).toBe(1);
 expect(await read()).toEqual({model:initial,edits:0,value:initial});
 return {read,work:await e('({...cancelWork,ms:performance.now()-cancelStart})')};
}

async function nextControlGesture(e,send,kind,pointer,read){
 if(pointer){
  await send('Emulation.setTouchEmulationEnabled',{enabled:false});
  const p=await point(e,'input',.8);
  for(const type of ['mousePressed','mouseReleased'])await send('Input.dispatchMouseEvent',{type,...p,button:'left',clickCount:1});
  const accepted=await read();
  expect(accepted.edits).toBe(1);
  expect(Number(accepted.model)).toBeGreaterThan(2);
  expect(accepted.value).toBe(accepted.model);
 }else if(kind==='range'){
  await e("document.querySelector('input').focus()");
  await key(send,'ArrowRight','ArrowRight',39);
  expect(await read()).toEqual({model:'3',edits:1,value:'3'});
 }else{
  await selectByTyping(e,send,'g','c');
  expect(await read()).toEqual({model:'c',edits:1,value:'c'});
 }
}

for(const mode of ['release','development'])for(const kind of ['range','select']){
 test(`${mode} ${kind} late change after cancellation leaves the accepted record`,async()=>{
  for(const n of [8,64])await page(`late-change-${kind}-${n}`,mode,async(e,send)=>{
   const {read,work}=await lateChange(e,send,kind);
   if(mode==='development'){
    expect(cancelWorkFails(work),JSON.stringify(work)).toBe(false);
    console.info(`LATE_CHANGE_WORK_${kind}_${n}=`+JSON.stringify(work));
   }
   await nextControlGesture(e,send,kind,kind==='range'&&n===64,read);
  },mode==='development'?cancelProbe:undefined);
 });
 test(`${mode} ${kind} late change without the cancelled guard commits the aborted gesture`,async()=>{
  await expect(page(`late-change-${kind}-8`,mode,(e,send)=>lateChange(e,send,kind),
   s=>once(s,"if(kind==='change'&&n._cancelled)return 'Dropped';",''))).rejects.toThrow('edits');
 });
}
for(const mode of ['release','development'])for(const [pointer,anchor] of [
 [true,"if(change)n.addEventListener('pointerdown',start);"],
 [false,'else if(n._cancelled)start()'],
])test(`${mode} retaining the cancelled mark blocks the next ${pointer?'pointer':'key'} gesture`,async()=>{
 await expect(page('late-change-range-64',mode,async(e,send)=>{
  const {read}=await lateChange(e,send,'range');
  await nextControlGesture(e,send,'range',pointer,read);
 },s=>once(once(s,anchor,''),freshSnapshot,staleSnapshot))).rejects.toThrow('1');
});
for(const kind of ['range','select'])test(`development extra abort work fails the ${kind} late change bound`,async()=>{
 for(const n of [8,64]){
  const {work}=await page(`late-change-${kind}-${n}`,'development',(e,send)=>lateChange(e,send,kind),s=>cancelProbe(s,true));
  expect(cancelWorkFails(work),JSON.stringify(work)).toBe(true);
 }
});
async function refusedText(e,send,composition=false){
 await e(`(()=>{const n=document.querySelector('input');n.focus();n.select()})()`);
 if(composition){await send('Input.imeSetComposition',{text:'draft',selectionStart:5,selectionEnd:5});expect(await e(`document.querySelector('input').value`)).toBe('draft');await send('Input.insertText',{text:'draft'})}else await send('Input.insertText',{text:'draft'});
 expect(await e(`({value:document.querySelector('input').value,model:document.querySelector('[data-testid=accepted]').textContent})`)).toEqual({value:'Initial',model:'Initial'});
}
for(const mode of ['release','development'])for(const composition of [false,true])test(`${mode} refused text ${composition?'composition commit':'input'} restores the accepted text without binding caching`,()=>page('refused-text',mode,(e,send)=>refusedText(e,send,composition),textAcceptance));

for(const mode of ['release','development']){
 for(const composition of [false,true])test(`${mode} text repair also works without a native value reader ${composition}`,()=>page('refused-text-no-reader',mode,(e,send)=>refusedText(e,send,composition)));
 for(const composition of [false,true])test(`${mode} missing ordinary text repair fails ${composition?'composition':'typing'}`,async()=>{await expect(page('refused-text',mode,(e,send)=>refusedText(e,send,composition),s=>once(textAcceptance(s),'if(!n._control){try{return run(e)}finally{controlRepair(n)}}','if(!n._control)return run(e);'))).rejects.toThrow('Initial')});
 test(`${mode} a cancelled composition retains the accepted text`,()=>page('refused-text',mode,async(e,send)=>{await e(`(()=>{const n=document.querySelector('input');n.focus();n.select()})()`);await send('Input.imeSetComposition',{text:'draft',selectionStart:5,selectionEnd:5});expect(await e(`document.querySelector('input').value`)).toBe('draft');await send('Input.imeSetComposition',{text:'',selectionStart:0,selectionEnd:0});expect(await e(`document.querySelector('input').value`)).toBe('Initial');expect(await e(`document.querySelector('[data-testid=accepted]').textContent`)).toBe('Initial')}));
}

function textProbe(s,excess=false){s=once(s,'<script>(()=>{',"<script>(()=>{globalThis.textWork={writes:0,turns:0};const textValue=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value');Object.defineProperty(HTMLInputElement.prototype,'value',{...textValue,set(v){textWork.writes++;return textValue.set.call(this,v)}});");s=once(s,'function turn(body){','function turn(body){textWork.turns++;');if(excess)s=once(s,'if(!n._control){try{return run(e)}finally{controlRepair(n)}}','if(!n._control){try{return run(e)}finally{controlRepair(n);n.value=n.model}}');return s}
function textWorkFails(r){return r.writes!==1||r.turns!==1}
for(const mode of ['release','development'])test(`${mode} refused text costs one turn and one write at 8 and 64 siblings`,async()=>{for(const n of [8,64])for(const seed of [false,true]){const r=await page(`refused-text-${n}`,mode,async(e,send)=>{await e(`textWork.writes=textWork.turns=0;globalThis.textStart=performance.now()`);await refusedText(e,send);return e(`({...textWork,ms:performance.now()-textStart})`)},s=>textProbe(s,seed));expect(textWorkFails(r),JSON.stringify(r)).toBe(seed);if(!seed)console.info(`TEXT_WORK_${mode}_${n}=`+JSON.stringify(r))}});
async function rebuiltChoice(e,send,choice){const expected=choice==='b'?['b','b']:['',''];expect(await e(`[...document.querySelectorAll('select')].map(n=>n.value)`)).toEqual(expected);await e(`globalThis.previousSelects=[...document.querySelectorAll('select')]`);await click(e,send,'button');expect(await e(`[...document.querySelectorAll('select')].every(n=>!previousSelects.includes(n))`)).toBe(true);expect(await e(`[...document.querySelectorAll('select')].map(n=>n.value)`)).toEqual(expected);expect(await e(`[...document.querySelectorAll('select')].map(n=>n.selectedIndex)`)).toEqual(choice==='b'?[2,2]:[0,0])}
for(const mode of ['release','development'])for(const choice of ['b','missing'])test(`${mode} constant select ${choice} retains its initial identity after real keyed recreation`,()=>page(`constant-${choice}`,mode,(e,send)=>rebuiltChoice(e,send,choice)));
for(const mode of ['release','development'])test(`${mode} losing the mounted choice fails real keyed recreation`,async()=>{await expect(page('constant-b',mode,(e,send)=>rebuiltChoice(e,send,'b'),s=>once(s,'function controlSelect(n){','function controlSelect(n){return;'))).rejects.toThrow('b')});

const rangeValue="Number(document.querySelector('input').value)";
function inspectColdRange(s){return once(s,'<script>(()=>{',`<script>globalThis.coldRange=${rangeValue}</script><script>(()=>{`)}
async function defaultRange(e,send){
 expect(await e('coldRange')).toBe(ranges.default[0]);
 expect(await e(rangeValue)).toBe(ranges.default[0]);
 await e(`document.querySelector('input').focus()`);
 await key(send,'ArrowRight','ArrowRight',39);
 expect(await e(`({value:${rangeValue},model:document.querySelector('[data-testid=accepted]').textContent})`)).toEqual({value:ranges.default[1],model:String(ranges.default[1])});
}
async function decimalRange(e,send){await e(`document.querySelector('input').focus()`);await key(send,'ArrowRight','ArrowRight',39);expect(await e(`({value:Number(document.querySelector('input').value),model:document.querySelector('[data-testid=accepted]').textContent})`)).toEqual({value:.85,model:'0.85'});expect(await e(`controlNumberProbe('0.8500000000000001','0.01','-1','1')`)).toBe(ranges.decimal)}
async function anyRange(e,send){
 const model="Number(document.querySelector('[data-testid=accepted]').textContent)";
 expect(await e("document.querySelector('input').step")).toBe('any');
 await e("document.querySelector('input').focus()");
 await key(send,'End','End',35);
 // The native setter clamps before dispatch. Supply just the raw read to
 // exercise the publisher's own bounds check through the real input reader.
 const values=await e(`(()=>{
   const n=document.querySelector('input'),native=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value');
   return [${model},...['-3.25','0.123456789123'].map(raw=>{
     let unread=true;
     Object.defineProperty(n,'value',{configurable:true,set:native.set,get(){
       if(unread){unread=false;return raw}
       return native.get.call(this);
     }});
     try{n.dispatchEvent(new InputEvent('input',{bubbles:true}))}
     finally{delete n.value}
     return ${model};
   })];
 })()`);
 expect(values).toEqual(ranges.any);
 expect(await e(rangeValue)).toBe(ranges.any[2]);
}
for(const mode of ['release','development']){
 test(`${mode} default-step range agrees with Range sanitize cold and live`,()=>page('range-default-step',mode,defaultRange,inspectColdRange));
 test(`${mode} decimal range reader agrees with Range sanitize`,()=>page('range-decimal',mode,decimalRange,exposeNumber));
}

for(const mode of ['release','development']){
 test(`${mode} missing range minimum changes the cold property with activation intact`,async()=>{
  await expect(page('range-default-step',mode,defaultRange,s=>inspectColdRange(once(s,' min="0.25"','')))).rejects.toThrow('2.25');
 });
 test(`${mode} an untidied number reader fails Range sanitize`,async()=>{await expect(page('range-decimal',mode,decimalRange,s=>exposeNumber(once(s,readFileSync(resolve(import.meta.dir,'../src/range-number.js'),'utf8'),'function controlNumber(value,step,min,max){return Number(value)}')))).rejects.toThrow('0.85')});
 test(`${mode} published step any clamps bounds and preserves precision`,()=>page('range-any',mode,anyRange));
 test(`${mode} step any without the clamp commits the out-of-bounds input`,async()=>{
  await expect(page('range-any',mode,anyRange,s=>once(s,"if(step?.toLowerCase()==='any')return clamped;","if(step?.toLowerCase()==='any')return Number(value);"))).rejects.toThrow('-3.25');
 });
}

function exposeNumber(s){const signature=s.match(/function controlNumber\([^)]*\)\{/)[0];return once(s,signature,'globalThis.controlNumberProbe=controlNumber;'+signature)}
function flatProbe(s,excess=false){
 s=once(s,'<script>(()=>{',"<script>(()=>{globalThis.flatWork={rows:0,scans:0,repairs:0,unrelated:0};const query=Element.prototype.querySelectorAll;Element.prototype.querySelectorAll=function(...args){const result=query.apply(this,args);flatWork.scans+=result.length;return result};");
 s=once(s,'let cursor=parent.firstElementChild;for(const row of rows){','let cursor=parent.firstElementChild;for(const row of rows){flatWork.rows++;');
 s=once(s,'function controlRepair(n){',"function controlRepair(n){flatWork.repairs++;if(n.dataset.testid==='retained')flatWork.unrelated++;");
 if(s.includes('const old=new Map(Array.from(parent.children,n=>[n.dataset.k,n]));'))s=once(s,'const old=new Map(Array.from(parent.children,n=>[n.dataset.k,n]));','const old=new Map(Array.from(parent.children,n=>(flatWork.scans++,[n.dataset.k,n])));');else s=once(s,'for(const n of parent.children)old.set(old.has(n.dataset.k)?Symbol():n.dataset.k,n);','for(const n of parent.children){flatWork.scans++;old.set(old.has(n.dataset.k)?Symbol():n.dataset.k,n);}');
 if(excess)s=once(s,'if(!pending)controlRepair(n)',"if(!pending){for(const c of r.querySelectorAll('input'))controlRepair(c)}");return s;
}
function flatFails(r){return r.rows>1||r.scans>1||r.repairs!==1||r.unrelated!==0}
async function flatRun(n,mode,seed=false){return page(`flat-${n}`,mode,async(e,send)=>{await e(`flatWork.rows=flatWork.scans=flatWork.repairs=flatWork.unrelated=0;globalThis.flatStart=performance.now();document.querySelector('input').focus()`);await key(send,' ','Space',32);expect(await e(`document.querySelector('input').checked`)).toBe(false);expect(await e(`document.querySelectorAll('[data-testid=retained]').length`)).toBe(n);return e(`({...flatWork,ms:performance.now()-flatStart})`)},s=>flatProbe(s,seed))}
for(const mode of ['release','development'])test(`${mode} flat controls repair one property without visiting constant siblings`,async()=>{const rows=[];for(const n of [8,64]){const r=await flatRun(n,mode);rows.push(r);console.info(`FLAT_WORK_${mode}_${n}=`+JSON.stringify(r))}expect(rows.filter(flatFails)).toEqual([])});

for(const mode of ['release','development'])test(`${mode} scanning flat siblings fails the same control law`,async()=>{for(const n of [8,64])expect(flatFails(await flatRun(n,mode,true))).toBe(true)});

function textAcceptance(s){if(s.includes('function repair(node){'))s=once(s,'function repair(node){if(!node._control)controlRepair(node)}','function repair(node){}');return s}

function checkboxPageBytes(s){const script=s.match(/<script[^>]*>([\s\S]*?)<\/script>/)?.[1];expect(script).toBeDefined();const row=Bun.TOML.parse(readFileSync(resolve(import.meta.dir,'../ratchets/native_checkbox_page.toml'),'utf8')).native_checkbox_page;expect(Buffer.byteLength(script)).toBeLessThanOrEqual(row.raw)}
test('release whole checkbox script stays under its publication ratchet',()=>{const html=readFileSync(resolve(temp,'one-checkbox-release.html'),'utf8');checkboxPageBytes(html);expect(()=>checkboxPageBytes(once(html,'<script>(()=>{','<script>(()=>{function carry(){return fetch("/unused")}'))).toThrow('toBeLessThanOrEqual')});
for(const mode of ['release','development'])test(`${mode} the whole one-checkbox page handles real input without transport effects`,()=>page('one-checkbox',mode,async(e,send)=>{await click(e,send);expect(await e(`document.querySelector('input').checked`)).toBe(true);await e(`document.querySelector('input').focus()`);await key(send,' ','Space',32);expect(await e(`document.querySelector('input').checked`)).toBe(false);expect(await e('controlRequests')).toBe(0)},s=>once(s,'<script>(()=>{','<script>(()=>{globalThis.controlRequests=0;const controlFetch=fetch;globalThis.fetch=(...args)=>{controlRequests++;return controlFetch(...args)};')));

async function flatAccepted(n,mode,seed=false){return page(`flat-accepted-${n}`,mode,async(e,send)=>{await e(`flatWork.rows=flatWork.scans=flatWork.repairs=flatWork.unrelated=0;globalThis.flatStart=performance.now();document.querySelector('input').focus()`);await key(send,' ','Space',32);expect(await e(`document.querySelector('input').checked`)).toBe(true);expect(await e(`document.querySelectorAll('[data-testid=retained]').length`)).toBe(n);return e(`({...flatWork,ms:performance.now()-flatStart})`)},s=>flatProbe(s,seed))}
function acceptedFlatFails(r){return r.rows>2||r.scans>2||r.repairs>3||r.unrelated!==0}
for(const mode of ['release','development'])test(`${mode} accepted flat checkbox edits do not visit constant siblings`,async()=>{const rows=[];for(const n of [0,8,64]){const r=await flatAccepted(n,mode);rows.push(r);console.info(`FLAT_ACCEPTED_${mode}_${n}=`+JSON.stringify(r))}expect(rows.filter(acceptedFlatFails)).toEqual([])});

for(const mode of ['release','development'])test(`${mode} an excess accepted-flat scan fails the same law`,async()=>{for(const n of [8,64])expect(acceptedFlatFails(await flatAccepted(n,mode,true))).toBe(true)});

for(const mode of ['release','development']){
 test(`${mode} default range agrees cold live and rebuilt`,async()=>{
  const live=await page('range-default-step',mode,async(e,send)=>{await defaultRange(e,send);return e(rangeValue)},inspectColdRange);
  await page('range-default-step-rebuilt',mode,async e=>{
   expect(await e('coldRange')).toBe(live);
   expect(await e(rangeValue)).toBe(live);
  },inspectColdRange);
 });
 test(`${mode} flat Boolean leaves agree with cold rebuilt publications`,async()=>{const read=e=>e(`[...document.querySelectorAll('input')].map(n=>n.checked)`);for(const n of [0,8,64]){const live=await page(`flat-accepted-${n}`,mode,async(e,send)=>{await click(e,send);return read(e)});expect(live).toEqual(Array(n+1).fill(true));expect(live).toEqual(await page(`flat-rebuilt-${n}`,mode,read));expect(live).toEqual(await page(`flat-rebuilt-${n}`,mode,read,s=>s.replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,'')))}});
}
for(const mode of ['release','development'])test(`${mode} missing Boolean leaf publication fails the real accepted gesture`,async()=>{for(const n of [8,64])await expect(page(`flat-accepted-${n}`,mode,async(e,send)=>{await click(e,send);expect(await e(`document.querySelector('input').checked`)).toBe(true)},s=>once(s,'function leafCommit(){','function leafCommit(){return;'))).rejects.toThrow('true')});

async function deferredDisabled(e,send){await click(e,send);await e(`new Promise(done=>setTimeout(done,0))`);expect(await e(`({checked:document.querySelector('input').checked,disabled:document.querySelector('input').disabled,model:document.querySelector('[data-testid=accepted]').textContent})`)).toEqual({checked:false,disabled:true,model:'false'})}
async function deferredSelect(e,send){await click(e,send,'select');await key(send,'Escape','Escape',27);await e(`new Promise(done=>setTimeout(done,0))`);expect(await e(`({value:document.querySelector('select').value,model:document.querySelector('[data-testid=accepted]').textContent})`)).toEqual({value:'b',model:'b'})}

async function blockedActivation(e,send,kind,block,gesture){
 const selector=kind==='select'?'select':'input';
 await e(`globalThis.activated=document.querySelector('${selector}')`);
 if(gesture==='Space'){
  await e('activated.focus()');
  await key(send,' ','Space',32);
 }else{
  const p=await point(e,selector,kind==='range'?.2:.5);
  for(const type of ['mousePressed','mouseReleased'])await send('Input.dispatchMouseEvent',{type,...p,button:'left',clickCount:1});
 }
 if(kind==='select')await key(send,'Escape','Escape',27);
 await e('new Promise(done=>setTimeout(done,0))');
 const result=await e(`({
   locked:document.querySelector('[data-testid=locked]').textContent,
   edits:document.querySelector('[data-testid=edits]').textContent,
   model:document.querySelector('[data-testid=accepted]').textContent,
   connected:activated.isConnected,
   blocked:activated.matches(':disabled')||!!activated.closest('[inert]'),
   value:activated.isConnected?String(activated.type==='checkbox'?activated.checked:activated.value):null
 })`);
 const pressed=gesture==='click'||kind==='checkbox';
 const model=kind==='checkbox'?'false':kind==='range'?(pressed?'3':'2'):(pressed?'b':'a');
 const connected=!pressed||block!=='removed';
 expect(result).toEqual({locked:String(pressed),edits:'0',model,connected,blocked:connected&&pressed,value:connected?model:null});
}
// The publisher does not admit fieldsets. Use an actual disabled fieldset at
// the same keyed position to exercise the browser's inherited disabled state.
function fieldset(s){
 const wrapper=s.match(/<div data-k="n1" [^>]*>.*?<\/div>/s)[0];
 s=once(s,wrapper,wrapper.replace(/^<div/,'<fieldset').replace(/<\/div>$/,'</fieldset>'));
 return once(s,"{tag:'div',key:'n1'+k,attrs:{inert:","{tag:'fieldset',key:'n1'+k,attrs:{disabled:");
}
for(const mode of ['release','development'])for(const kind of ['checkbox','range','select'])
for(const block of ['disabled','inert','ancestor','fieldset','removed'])for(const gesture of ['click','Space']){
 const fixture=`blocked-${kind}-${block==='fieldset'?'ancestor':block}`;
 test(`${mode} blocked activation ${kind} ${block} by ${gesture} ends at the accepted record`,
  ()=>page(fixture,mode,(e,send)=>blockedActivation(e,send,kind,block,gesture),block==='fieldset'?fieldset:undefined));
}
for(const mode of ['release','development'])test(`${mode} an own-disabled check admits a change under a disabled fieldset`,async()=>{
 await expect(page('blocked-checkbox-ancestor',mode,
  (e,send)=>blockedActivation(e,send,'checkbox','fieldset','Space'),
  s=>once(fieldset(s),"||n.matches(':disabled')||","||n.disabled||"))).rejects.toThrow('edits');
});

for(const mode of ['release','development']){
 test(`${mode} regression deferred disabled checkbox activation ends at its accepted model`,()=>page('deferred-disabled',mode,deferredDisabled));
 test(`${mode} regression deferred select Escape ends at its accepted model`,()=>page('deferred-select',mode,deferredSelect));
}

for(const mode of ['release','development']){
 test(`${mode} missing activation fallback fails the disabled checkbox regression`,async()=>{await expect(page('deferred-disabled',mode,deferredDisabled,s=>once(s,'if(n._activation===activation)','if(false&&n._activation===activation)'))).rejects.toThrow('checked')});
 test(`${mode} missing select dismissal repair fails the deferred choice regression`,async()=>{await expect(page('deferred-select',mode,deferredSelect,s=>once(once(s,'if(n._activation===activation)','if(false&&n._activation===activation)'),"e.key==='Escape'&&n.localName==='select'","e.key==='Escape'&&n.localName==='select'&&n._observed"))).rejects.toThrow('value')});
}

function activationProbe(s,excess=false){s=once(s,'function controlRead(n){','function controlRead(n){if(globalThis.activationWork)activationWork.reads++;');s=once(s,'function controlRepair(n){',"function controlRepair(n){if(globalThis.activationWork){activationWork.repairs++;if(n.dataset.testid==='retained')activationWork.unrelated++;}");s=once(s,'function turn(body){','function turn(body){if(globalThis.activationWork)activationWork.turns++;');if(excess)s=once(s,'if(n._activation===activation){',"if(n._activation===activation){for(const c of r.querySelectorAll('input'))controlRepair(c);");return s}
function activationFails(r){return r.reads!==0||r.turns!==1||r.repairs>4||r.unrelated!==0}
for(const mode of ['release','development'])for(const kind of ['disabled','select'])test(`${mode} deferred ${kind} activation work stays bounded beside 8 and 64 controls`,async()=>{for(const n of [8,64])for(const seed of [false,true]){const result=await page(`deferred-${kind}-${n}`,mode,async(e,send)=>{await e(`globalThis.activationWork={reads:0,turns:0,repairs:0,unrelated:0};globalThis.activationStart=performance.now()`);await (kind==='disabled'?deferredDisabled:deferredSelect)(e,send);return e(`({...activationWork,ms:performance.now()-activationStart})`)},s=>activationProbe(s,seed));expect(activationFails(result),JSON.stringify(result)).toBe(seed);if(!seed)console.info(`ACTIVATION_WORK_${mode}_${kind}_${n}=`+JSON.stringify(result))}});
async function dirtyTurn(e,send,counterOnly=false){await click(e,send);expect(await e(`document.querySelector('input').checked`)).toBe(false);await click(e,send,'[data-testid=bump]');expect(await e(`document.querySelector('[data-testid=count]').textContent`)).toBe('1');expect(await e(`document.querySelector('input').checked`)).toBe(true);if(counterOnly)return;await click(e,send,'[data-testid=toggle]');expect(await e(`document.querySelector('input').checked`)).toBe(false)}
for(const mode of ['release','development'])test(`${mode} regression dirty unread checkbox is repaired by an unrelated turn`,async()=>{for(const n of [0,8,64])await page(`dirty-${n}`,mode,(e,send)=>dirtyTurn(e,send))});

function dirtyProbe(s,excess=false){s=flatProbe(s);s=once(s,'function turn(body){','function turn(body){if(globalThis.flatWork)flatWork.turns++;');if(excess)s=once(s,'function controlFlush(){',"function controlFlush(){for(const n of r.querySelectorAll('input'))controlRepair(n);");return s}
function dirtyFails(r){return r.turns!==1||r.repairs>4||r.unrelated!==0||r.rows>8||r.scans>8}
for(const mode of ['release','development']){
 test(`${mode} dirty unread repair stays within its touched set at 8 and 64 siblings`,async()=>{for(const n of [8,64])for(const seed of [false,true]){const result=await page(`dirty-${n}`,mode,async(e,send)=>{await e(`flatWork.rows=flatWork.scans=flatWork.repairs=flatWork.unrelated=0;flatWork.turns=0;globalThis.dirtyStart=performance.now()`);await dirtyTurn(e,send,true);return e(`({...flatWork,ms:performance.now()-dirtyStart})`)},s=>dirtyProbe(s,seed));expect(dirtyFails(result),JSON.stringify(result)).toBe(seed);if(!seed)console.info(`DIRTY_WORK_${mode}_${n}=`+JSON.stringify(result))}});
 test(`${mode} missing dirty-set repair fails the unrelated-turn regression`,async()=>{await expect(page('dirty-8',mode,dirtyTurn,s=>once(s,'function controlFlush(){','function controlFlush(){return;'))).rejects.toThrow('true')});
}

for(const mode of ['release','development']){
 test(`${mode} unread dirty control and counter agree with cold rebuilt publication`,async()=>{const read=e=>e(`({checks:[...document.querySelectorAll('input')].map(n=>n.checked),count:document.querySelector('[data-testid=count]').textContent})`);for(const n of [0,8,64]){const live=await page(`dirty-${n}`,mode,async(e,send)=>{await dirtyTurn(e,send,true);return read(e)});for(const cold of [false,true])expect(live).toEqual(await page(`dirty-rebuilt-${n}`,mode,read,s=>cold?s.replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,''):s))}});
 test(`${mode} missing numeric leaf publication fails the counter beside an unread checkbox`,async()=>{await expect(page('dirty-8',mode,(e,send)=>dirtyTurn(e,send),s=>once(s,'function leafCommit(){','function leafCommit(){return;'))).rejects.toThrow('1')});
 test(`${mode} an unrelated refusal preserves the dirty set and accepted records`,()=>page('dirty-refused-8',mode,dirtyRefusal,dirtyStateProbe));
 test(`${mode} losing the dirty set on refusal fails the next accepted turn`,async()=>{await expect(page('dirty-refused-8',mode,dirtyRefusal,s=>once(dirtyStateProbe(s),'function turn(body){','function turn(body){controlDirty.clear();'))).rejects.toThrow('1')});
}
test('the unread input listener is omitted when every controlled node has a reader',()=>{for(const mode of ['release','development']){expect(readFileSync(resolve(temp,`one-checkbox-${mode}.html`),'utf8').includes('const controlDirty=')).toBe(false);expect(readFileSync(resolve(temp,`dirty-8-${mode}.html`),'utf8').includes('const controlDirty=')).toBe(true)}});

function dirtyStateProbe(s){return once(s,'function controlFlush(){','globalThis.controlDirtyProbe=()=>controlDirty.size;function controlFlush(){')}
async function dirtyRefusal(e,send){await click(e,send);expect(await e('controlDirtyProbe()')).toBe(1);await click(e,send,'[data-testid=bump]');expect(await e(`document.querySelector('[data-testid=count]').textContent`)).toBe('0');expect(await e('controlDirtyProbe()')).toBe(1);expect(await e(`document.querySelector('input').checked`)).toBe(false);await click(e,send,'[data-testid=settle]');expect(await e(`document.querySelector('input').checked`)).toBe(true);expect(await e(`document.querySelector('[data-testid=count]').textContent`)).toBe('1')}
async function endpoints(e,send,i){const expected=JSON.parse(readFileSync(resolve(temp,'endpoint-oracle.json'),'utf8'))[i];await e(`document.querySelector('input').focus()`);for(const [at,name,number] of [[0,'Home',36],[1,'End',35]]){await key(send,name,name,number);expect(await e(`Number(document.querySelector('[data-testid=accepted]').textContent)`)).toBe(expected[at])}}
for(const mode of ['release','development'])test(`${mode} regression subnanodecimal range endpoints agree with the runner`,async()=>{for(const i of [0,1,2])await page(`endpoint-${i}`,mode,(e,send)=>endpoints(e,send,i))});

async function endpointHome(e,send){const expected=JSON.parse(readFileSync(resolve(temp,'endpoint-oracle.json'),'utf8'))[0][0];await e(`document.querySelector('input').focus()`);await key(send,'Home','Home',36);expect(await e(`Number(document.querySelector('[data-testid=accepted]').textContent)`)).toBe(expected)}
for(const mode of ['release','development'])test(`${mode} regression Home retains the subnanodecimal minimum`,()=>page('endpoint-0',mode,endpointHome));

async function numericOracle(e){const rows=JSON.parse(readFileSync(resolve(temp,'numeric-oracle.json'),'utf8'));expect(rows.length).toBeGreaterThanOrEqual(49);expect(await e(`(${JSON.stringify(rows)}).map(row=>controlNumberProbe(...row.slice(0,4)))`)).toEqual(rows.map(row=>row[4]))}
for(const mode of ['release','development'])test(`${mode} complete range reader operation agrees with 49 runner cases`,()=>page('range-decimal',mode,numericOracle,exposeNumber));

const numericSeeds=[
 ['initial clamp','clamped=Math.min(hi,Math.max(lo,Number(value)))','clamped=Number(value)'],
 ['step snapping','let snapped=lo+Math.floor((clamped-lo)/size+0.5)*size;','let snapped=clamped;'],
 ['upper step','if(snapped>hi)snapped-=size;',''],
 ['decimal rounding','const tidy=Math.round(Math.abs(snapped)*1e9)/1e9*Math.sign(snapped);','const tidy=snapped;'],
 ['final clamp','return Math.min(hi,Math.max(lo,tidy));','return tidy;'],
 ['any precision',"if(step?.toLowerCase()==='any')return clamped;",'']
];
for(const mode of ['release','development'])for(const [name,anchor,replacement] of numericSeeds)test(`${mode} missing range ${name} fails the runner comparison`,async()=>{await expect(page('range-decimal',mode,numericOracle,s=>exposeNumber(once(s,anchor,replacement)))).rejects.toThrow('toEqual')});
function numberWorkProbe(s,excess=false){s=once(s,'function controlNumber(value,step,min,max){','function controlNumber(value,step,min,max){if(globalThis.numberWork)numberWork.conversions++;');s=once(s,'function controlRead(n){','function controlRead(n){if(globalThis.numberWork)numberWork.reads++;');s=once(s,'function turn(body){','function turn(body){if(globalThis.numberWork)numberWork.turns++;');if(excess)s=once(s,'return Math.min(hi,Math.max(lo,tidy));','if(!globalThis.numberSeed){globalThis.numberSeed=true;try{controlNumber(value,step,min,max)}finally{globalThis.numberSeed=false}}return Math.min(hi,Math.max(lo,tidy));');return s}
function numberFails(r){return r.conversions!==2||r.reads!==2||r.turns!==2}
for(const mode of ['release','development'])test(`${mode} range endpoints convert once per reader beside 8 and 64 controls`,async()=>{for(const n of [8,64])for(const seed of [false,true]){const result=await page(`endpoint-0-${n}`,mode,async(e,send)=>{await e(`globalThis.numberWork={conversions:0,reads:0,turns:0};globalThis.numberStart=performance.now()`);await endpoints(e,send,0);return e(`({...numberWork,ms:performance.now()-numberStart})`)},s=>numberWorkProbe(s,seed));expect(numberFails(result),JSON.stringify(result)).toBe(seed);if(!seed)console.info(`NUMBER_WORK_${mode}_${n}=`+JSON.stringify(result))}});
for(const mode of ['release','development'])test(`${mode} range endpoints agree live and rebuilt before and after activation`,async()=>{const read=e=>e(`({value:document.querySelector('input').value,model:document.querySelector('[data-testid=accepted]').textContent})`);for(const i of [0,1,2]){const live=await page(`endpoint-${i}`,mode,async(e,send)=>{await endpoints(e,send,i);return read(e)});for(const cold of [false,true])expect(live).toEqual(await page(`endpoint-rebuilt-${i}`,mode,read,s=>cold?s.replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,''):s))}});

for(const mode of ['release','development'])test(`${mode} missing observed range bounds fails the native Home regression`,async()=>{await expect(page('endpoint-0',mode,endpointHome,s=>once(s,'step:n.step,min:n.min,max:n.max','step:n.step'))).rejects.toThrow('1e-10')});

for(const mode of ['release','development'])test(`${mode} deferred activation repairs agree with cold rebuilt states`,async()=>{for(const kind of ['disabled','select']){const read=e=>e(kind==='disabled'?`({checked:document.querySelector('input').checked,disabled:document.querySelector('input').disabled,model:document.querySelector('[data-testid=accepted]').textContent})`:`({value:document.querySelector('select').value,model:document.querySelector('[data-testid=accepted]').textContent})`);const live=await page(`deferred-${kind}`,mode,async(e,send)=>{await (kind==='disabled'?deferredDisabled:deferredSelect)(e,send);return read(e)});for(const cold of [false,true])expect(live).toEqual(await page(`deferred-${kind}-rebuilt`,mode,read,s=>cold?s.replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,''):s))}});

const coldMarkup=s=>s.replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,'');
const listCount=e=>e("document.querySelector('[data-testid=count]').textContent");
async function countInList(e,send){
 expect(await listCount(e)).toBe('0');
 await click(e,send,'[data-testid=bump]');
 expect(await listCount(e)).toBe('1');
}
function copiedLeaf(s){
 const row=s.match(/kept\('n7',k,\[(?:hostStyles,)?s0\],.+?(?=,kept\('n8')/)?.[0];
 expect(row).toContain('"count"');
 const kept=row.includes('[hostStyles,s0]')?'hostStyles':'';
 const inputs=kept?`${kept},s0`:'s0';
 const leaf=once(row,`kept('n7',k,[${inputs}],`,`leaf('n7',k,()=>[${inputs}],`).slice(0,-1)+',[0])';
 s=once(once(s,'const leafInputs=[1];','const leafInputs=[0,1];'),row,leaf);
 for(const n of ['n0','n6'])s=once(s,`kept('${n}',k,[${inputs}],`,`kept('${n}',k,[${kept}],`);
 return s;
}
for(const mode of ['release','development']){
 test(`${mode} counter directly in a copied list row updates and agrees with a cold rebuild`,async()=>{
  for(const name of ['list-counter','list-counter-styled'])await page(name,mode,countInList);
  for(const mutate of [undefined,coldMarkup])expect(await page('list-counter-rebuilt',mode,listCount,mutate)).toBe('1');
 });
 test(`${mode} subscribing a copied list row freezes the counter`,async()=>{
  await expect(page('list-counter',mode,countInList,copiedLeaf)).rejects.toThrow('Received: "0"');
 });
}

async function changeAfterEscape(e,send,pending,withInput=pending){
 await e(`document.querySelector('select').focus()`);
 if(pending)await e(`document.querySelector('select').dispatchEvent(new Event('input'))`);
 await key(send,'Escape','Escape',27);
 await e(`(()=>{const n=document.querySelector('select');n.value='c';${withInput?"n.dispatchEvent(new Event('input'));":''}n.dispatchEvent(new Event('change'));})()`);
 const state=await selectState(e);
 expect(state).toEqual({value:'c',model:'c',edits:'1'});
 return state;
}
const selectState=e=>e(`({
 value:document.querySelector('select').value,
 model:document.querySelector('[data-testid=accepted]').textContent,
 edits:document.querySelector('[data-testid=edits]').textContent
})`);
for(const mode of ['release','development']){
 for(const [pending,withInput] of [[false,false],[false,true],[true,true]])test(
  `${mode} ${pending?'cancelled select gesture':'closed select Escape'} accepts ${withInput?'input then change':'change alone'}`,
  ()=>page('late-change-select-8',mode,(e,send)=>changeAfterEscape(e,send,pending,withInput)));
 test(`${mode} a change after Escape agrees with both cold and activated markup`,async()=>{
  const live=await page('select-after-escape-paired',mode,(e,send)=>changeAfterEscape(e,send,true));
  for(const mutate of [undefined,coldMarkup])expect(await page('select-after-escape-rebuilt',mode,selectState,mutate)).toEqual(live);
 });
 for(const [pending,anchor,replacement] of [
  [false,'n._cancelled=change&&!!(n._observed||n._activation);','n._cancelled=change;'],
  [true,freshSnapshot,staleSnapshot],
 ])test(`${mode} a stale mark suppresses ${pending?'fresh input and change':'change after closed Escape'}`,async()=>{
  await expect(page('late-change-select-8',mode,(e,send)=>changeAfterEscape(e,send,pending),s=>once(s,anchor,replacement))).rejects.toThrow('edits');
 });
 test(`${mode} a stale mark suppresses change after an authored input reader`,async()=>{
  await expect(page('select-after-escape-paired',mode,(e,send)=>changeAfterEscape(e,send,true),
   s=>once(s,"if(kind==='input'||kind==='change'&&!n._observed){n._cancelled=false;", "if(kind==='input'||kind==='change'&&!n._observed){"))).rejects.toThrow('edits');
 });
}

async function decimalGrammar(e){
 const rows=JSON.parse(readFileSync(resolve(temp,'range-grammar.json'),'utf8'));
 expect(rows.length).toBe(33);
 const actual=await e(`(${JSON.stringify(rows)}).map(([s,...args])=>controlNumberProbe(...args.slice(0,4)))`);
 expect(rows.flatMap(([s,value,step,min,max,expected],i)=>
   actual[i]===expected?[]:[{s,value,step,min,max,expected,actual:actual[i]}])).toEqual([]);
}
async function hexStep(e,send){
 await e("document.querySelector('input').focus()");
 await key(send,'ArrowRight','ArrowRight',39);
 const state=await rangeState(e);
 expect(state).toEqual({model:'3',value:'3'});
 return state;
}
const rangeState=e=>e(`({
 model:document.querySelector('[data-testid=accepted]').textContent,
 value:document.querySelector('input').value
})`);
const legacyNumber=s=>once(s,
 "const number=(s,f)=>/^[+-]?(?:\\d+\\.?\\d*|\\.\\d+)(?:e[+-]?\\d+)?$/i.test(s)&&Number.isFinite(+s)?+s:f;",
 "const number=(s,f)=>s&&Number.isFinite(+s)?+s:f;");
for(const mode of ['release','development']){
 test(`${mode} native range with hexadecimal step advances by one and agrees with a rebuild`,async()=>{
  const live=await page('range-hex',mode,hexStep);
  for(const mutate of [undefined,coldMarkup])expect(await page('range-hex-rebuilt',mode,rangeState,mutate)).toEqual(live);
 });
 test(`${mode} finite decimal grammar agrees with the runner for all range attributes`,()=>page('range-decimal',mode,decimalGrammar,exposeNumber));
 test(`${mode} a permissive numeric parser disagrees with the runner`,async()=>{
  await expect(page('range-decimal',mode,decimalGrammar,s=>exposeNumber(legacyNumber(s)))).rejects.toThrow('0x10');
 });
}

function retiredProbe(s){
 return once(s,'function controlFlush(){','globalThis.retiredDirty=()=>controlDirty.size;function controlFlush(){');
}
async function retiredRoute(e,send,n,mode){
 await click(e,send);
 expect(await e('retiredDirty()')).toBe(1);
 await click(e,send,'[data-testid=next]');
 await fixtureReady({evaluate:e},'live route',"location.pathname==='/next' && !!document.querySelector('[data-testid=mount]')");
 const result=await e(`(()=>{
  const start=performance.now(),retirement=retiredDirty();
  const toggle=document.querySelector('[data-testid=mount]');
  let rounds=0;
  for(let i=0;i<${n};i++){
   const control=document.querySelector('input');
   if(!control)throw Error('Continuation failed to mount the control');
   control.click();
   toggle.click();
   if(control.isConnected)throw Error('Continuation failed to remove the control');
   toggle.click();
   rounds++;
  }
  return {retirement,retained:retiredDirty(),rounds,ms:performance.now()-start};
 })()`);
 console.info(`DIRTY_${mode}_${n}=`+JSON.stringify(result));
 expect(result).toMatchObject({retirement:0,retained:0,rounds:n});
}
for(const mode of ['release','development']){
 for(const n of [8,64])test(`${mode} ${mode==='release'?'retired':'active'} dirty set stays empty across ${n} route rounds`,
  ()=>page('retire-dynamic',mode,(e,send)=>retiredRoute(e,send,n,mode),retiredProbe));
 test(`${mode} scalar cold route repairs its unread control after a counter turn`,()=>page('retire-scalar',mode,(e,send)=>dirtyTurn(e,send,true)));
}
for(const n of [8,64])test(`release a still-registered retired listener retains ${n} removed controls`,async()=>{
 await expect(page('retire-dynamic','release',(e,send)=>retiredRoute(e,send,n,'seed'),
  s=>retiredProbe(once(s,"r.removeEventListener('input',controlObserve,true);",'')))).rejects.toThrow(`"retained": ${n}`);
});
test('release retirement without clearing keeps an already dirty control',async()=>{
 await expect(page('retire-dynamic','release',(e,send)=>retiredRoute(e,send,8,'seed'),
  s=>retiredProbe(once(s,"r.removeEventListener('input',controlObserve,true);controlDirty.clear();","r.removeEventListener('input',controlObserve,true);")))).rejects.toThrow('"retirement": 1');
});
test('release a cancelled navigation leaves the cold route and its dirty set live',()=>page('retire-dynamic','release',async(e,send)=>{
 await click(e,send);
 let release,started;
 const held=new Promise(done=>release=done),request=new Promise(done=>started=done);
 holdRegion=()=>{started();return held};
 try{
  await e(`globalThis.finishedRoute=navigation.navigate('/next').finished.then(()=>null,e=>e.name);void 0`);
  expect(await Promise.race([request.then(()=>true),Bun.sleep(1000).then(()=>false)])).toBe(true);
  await send('Page.stopLoading');
  expect(await e('finishedRoute')).toBe('AbortError');
  expect(await e('[location.pathname,retiredDirty(),document.querySelector("input").checked]')).toEqual(['/',1,false]);
 }finally{holdRegion=undefined;release()}
},retiredProbe));
