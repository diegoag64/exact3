import {beforeAll,afterAll,test,expect} from 'bun:test';
import {readFileSync,mkdtempSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';
let browser,server,temp,html,ranges;
const seedFailures=[];
function once(s,a,b){const count=s.split(a).length-1;if(count!==1){seedFailures.push({anchor:a,count});throw Error('seed needs one anchor: '+a)}return s.replace(a,b)}
beforeAll(async()=>{
 temp=process.env.EXACT_CONTROL_REPAIRS_MAIN||mkdtempSync(resolve(tmpdir(),'exact-control-repairs-'));
 if(!process.env.EXACT_CONTROL_REPAIRS_MAIN){const child=Bun.spawn(['cargo','test','-q','-p','exact-static-web','--test','native_control_repairs'],{env:{...process.env,EXACT_CONTROL_REPAIRS:temp},stdout:'inherit',stderr:'inherit'});expect(await child.exited).toBe(0)}
 ranges=JSON.parse(readFileSync(resolve(temp,'range-oracle.json'),'utf8'));
 server=Bun.serve({port:0,fetch:()=>new Response(html,{headers:{'content-type':'text/html'}})});
 browser=await cdpBrowser();
},120000);
afterAll(async()=>{await browser?.close();server?.stop(true);if(temp&&!process.env.EXACT_CONTROL_REPAIRS_MAIN)rmSync(temp,{recursive:true,force:true});expect(seedFailures).toEqual([])});
async function page(name,mode,check,mutate=s=>s){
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

for(const mode of ['release','development'])for(const kind of ['range','select'])test(`${mode} missing ${kind} cancellation fails immediate observation cleanup`,async()=>{await expect(page(`cancel-${kind}`,mode,(e,send)=>cancelGesture(kind,e,send),s=>once(s,"const cancel=()=>{n._observed=null;",'const cancel=()=>{'))).rejects.toThrow('toBeNull')});

function cancelProbe(s,excess=false){s=once(s,'function controlRepair(n){','function controlRepair(n){if(globalThis.cancelWork)cancelWork.repairs++;');s=once(s,'function controlRead(n){','function controlRead(n){if(globalThis.cancelWork)cancelWork.reads++;');s=once(s,'function turn(body){','function turn(body){if(globalThis.cancelWork)cancelWork.turns++;');if(excess)s=once(s,'if(r.contains(n))controlRepair(n)','if(r.contains(n)){controlRepair(n);controlRepair(n)}');return s}
function cancelWorkFails(r){return r.repairs!==1||r.reads!==0||r.turns!==0}
for(const mode of ['release','development'])for(const kind of ['range','select'])test(`${mode} ${kind} cancel costs one repair and no read or turn beside 8 and 64 controls`,async()=>{for(const n of [8,64]){const r=await page(`cancel-${kind}-${n}`,mode,(e,send)=>cancelGesture(kind,e,send),s=>cancelProbe(s));expect(cancelWorkFails(r),JSON.stringify(r)).toBe(false);console.info(`CANCEL_WORK_${mode}_${kind}_${n}=`+JSON.stringify(r));const seed=await page(`cancel-${kind}-${n}`,mode,(e,send)=>cancelGesture(kind,e,send),s=>cancelProbe(s,true));expect(cancelWorkFails(seed)).toBe(true)}});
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

async function defaultRange(e,send){expect(await e(`Number(document.querySelector('input').value)`)).toBe(ranges.default[0]);await e(`document.querySelector('input').focus()`);await key(send,'ArrowRight','ArrowRight',39);expect(await e(`({value:Number(document.querySelector('input').value),model:document.querySelector('[data-testid=accepted]').textContent})`)).toEqual({value:ranges.default[1],model:String(ranges.default[1])})}
async function decimalRange(e,send){await e(`document.querySelector('input').focus()`);await key(send,'ArrowRight','ArrowRight',39);expect(await e(`({value:Number(document.querySelector('input').value),model:document.querySelector('[data-testid=accepted]').textContent})`)).toEqual({value:.85,model:'0.85'});expect(await e(`controlNumberProbe('0.8500000000000001')`)).toBe(ranges.decimal)}
for(const mode of ['release','development']){
 test(`${mode} default-step range agrees with Range sanitize cold and live`,()=>page('range-default-step',mode,defaultRange));
 test(`${mode} decimal range reader agrees with Range sanitize`,()=>page('range-decimal',mode,decimalRange,exposeNumber));
}

for(const mode of ['release','development']){
 test(`${mode} missing default range minimum fails parity`,async()=>{await expect(page('range-default-step',mode,defaultRange,s=>once(s,' min="0"','').replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,''))).rejects.toThrow('3')});
 test(`${mode} an untidied number reader fails Range sanitize`,async()=>{await expect(page('range-decimal',mode,decimalRange,s=>once(s,"function controlNumber(value,step){const n=Number(value);return step?.toLowerCase()==='any'?n:Math.round(Math.abs(n)*1e9)/1e9*Math.sign(n)}",'globalThis.controlNumberProbe=controlNumber;function controlNumber(value,step){return Number(value)}'))).rejects.toThrow('0.85')});
 test(`${mode} step any keeps its full numeric precision`,()=>page('range-decimal',mode,async e=>{expect(await e(`controlNumberProbe('0.123456789123','ANY')`)).toBe(ranges.any)},exposeNumber));
}

function exposeNumber(s){const signature=s.includes('function controlNumber(value,step){')?'function controlNumber(value,step){':'function controlNumber(value){';return once(s,signature,'globalThis.controlNumberProbe=controlNumber;'+signature)}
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
 test(`${mode} default range agrees cold live and rebuilt`,async()=>{const read=e=>e(`({value:Number(document.querySelector('input').value),min:document.querySelector('input').min})`),cold=await page('range-default-step',mode,read,s=>s.replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,''));expect(cold).toEqual({value:ranges.default[0],min:'0'});const live=await page('range-default-step',mode,async(e,send)=>{expect(await read(e)).toEqual(cold);await defaultRange(e,send);return read(e)});expect(live).toEqual(await page('range-default-step-rebuilt',mode,read))});
 test(`${mode} flat Boolean leaves agree with cold rebuilt publications`,async()=>{const read=e=>e(`[...document.querySelectorAll('input')].map(n=>n.checked)`);for(const n of [0,8,64]){const live=await page(`flat-accepted-${n}`,mode,async(e,send)=>{await click(e,send);return read(e)});expect(live).toEqual(Array(n+1).fill(true));expect(live).toEqual(await page(`flat-rebuilt-${n}`,mode,read));expect(live).toEqual(await page(`flat-rebuilt-${n}`,mode,read,s=>s.replace(/<script\b[^>]*>[\s\S]*?<\/script>/g,'')))}});
}
for(const mode of ['release','development'])test(`${mode} missing Boolean leaf publication fails the real accepted gesture`,async()=>{for(const n of [8,64])await expect(page(`flat-accepted-${n}`,mode,async(e,send)=>{await click(e,send);expect(await e(`document.querySelector('input').checked`)).toBe(true)},s=>once(s,'function leafCommit(){','function leafCommit(){return;'))).rejects.toThrow('true')});
