import {Cdp,chromium,quitBrowser} from '../../tools/browser/launch.mjs';
import {spawn} from 'node:child_process';
import {createServer} from 'node:http';
import {readFileSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {createInterface} from 'node:readline';
import {randomBytes} from 'node:crypto';

const [dir,holder,launchRevision]=process.argv.slice(2),site=join(dir,'publication');
let routes;try{routes=JSON.parse(readFileSync(join(site,'routes.json')));}catch(error){if(error.code!=='ENOENT')throw error;routes=[{pattern:'/',document:'index.html'}];}
if(!Array.isArray(routes))routes=Object.entries(routes).map(([pattern,document])=>({pattern,document}));
let browser,cdp,exited,server,context,page,documentId,closing=false,booted=false;
let at={applied:0,presented:0},generation=1;
let nextEdit=0,awaitingEdit=0,acceptedEdit=0;
const session=randomBytes(6).readUIntBE(0,6),emit=value=>process.stdout.write(JSON.stringify(value)+'\n');
const call=(method,params={})=>cdp.send(method,params,page);
async function evaluate(expression){
  const result=await call('Runtime.evaluate',{expression,awaitPromise:true,returnByValue:true});
  if(result.exceptionDetails)throw Error(result.exceptionDetails.text+': '+JSON.stringify(result.exceptionDetails.exception));
  return result.result.value;
}
const surface='document.body.sessionHost';
async function settle(){
  await evaluate('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))');
  return evaluate(surface+'.frame()');
}
async function fresh(){
  if(context)await cdp.send('Target.disposeBrowserContext',{browserContextId:context});
  ({browserContextId:context}=await cdp.send('Target.createBrowserContext'));
  const {targetId}=await cdp.send('Target.createTarget',{url:'about:blank',browserContextId:context});
  ({sessionId:page}=await cdp.send('Target.attachToTarget',{targetId,flatten:true}));
  await call('Page.enable');
  await call('Runtime.enable');
  await call('Runtime.addBinding',{name:'exactSessionRestore'});
  await call('Page.addScriptToEvaluateOnNewDocument',{source:(process.env.EXACT_SESSION_HOLD_PRESENTATION?'self.exactSessionHeld=true;':'')+"self.exactSessionDocument=crypto.randomUUID();self.exactSessionCold=true;self.fetch=(url,options)=>new Promise((resolve,reject)=>{options.signal.addEventListener('abort',()=>reject(new DOMException('Cancelled','AbortError')));});"});
  booted=false;documentId=undefined;at={applied:0,presented:0};
  awaitingEdit=acceptedEdit=0;
}
async function stop(){
  if(closing)return;closing=true;
  if(browser)await quitBrowser(browser,cdp,exited,{kill:()=>browser.kill('SIGKILL')});
  if(server){server.closeAllConnections();await new Promise(resolve=>server.close(resolve));}
}
class InputRefusal extends Error {
  constructor(verb,id,reason,missing){
    super(verb+' `'+id+'`: '+reason);
    this.missing=missing;
  }
}
function browserInput(host,verb,id,motion){
  const node=host.node(id);
  if(!node)return {missing:true,reason:'use a mounted test id'};
  const style=getComputedStyle(node);
  const scrolls=value=>/^(auto|scroll)$/.test(value);
  const horizontal=!scrolls(style.overflowY)&&scrolls(style.overflowX);
  const eligible=verb==='scroll'?scrolls(horizontal?style.overflowX:style.overflowY):
    verb==='type'?node.matches('input:read-write,textarea:read-write')||node.isContentEditable:
    node.matches('button,input,select,textarea,a[href],summary,[role="button"]')||
      node.onclick||node._eventRun||Object.keys(node._events||{}).some(key=>key.startsWith('click:'));
  if(!eligible)return {reason:'use a control that accepts this input'};
  if(node.closest('[inert],[aria-disabled="true"]')||node.matches(':disabled')||
     !node.checkVisibility({checkOpacity:true,checkVisibilityCSS:true})){
    return {reason:'enable and reveal the control'};
  }
  if(verb==='scroll'){
    const maximum=Math.max(0,horizontal?node.scrollWidth-node.clientWidth:node.scrollHeight-node.clientHeight);
    const old=horizontal?node.scrollLeft:node.scrollTop;
    const offset=Math.max(0,Math.min(maximum,motion==='Start'?0:motion==='End'?maximum:motion.By!==undefined?old+motion.By:motion.Offset));
    if(!Number.isFinite(offset))return {reason:'use a finite scroll offset'};
    node.scrollTo({left:horizontal?offset:node.scrollLeft,top:horizontal?node.scrollTop:offset,behavior:'instant'});
    return {offset:horizontal?node.scrollLeft:node.scrollTop,maximum};
  }
  node.scrollIntoView({block:'center'});
  const box=node.getBoundingClientRect();
  return {x:box.x+box.width/2,y:box.y+box.height/2};
}
async function input(verb,id,motion){
  const result=await evaluate(`(${browserInput})(${surface},${JSON.stringify(verb)},${JSON.stringify(id)},${JSON.stringify(motion)})`);
  if(result.reason)throw new InputRefusal(verb,id,result.reason,Boolean(result.missing));
  return result;
}
async function inputBox(verb,id){
  const box=await input(verb,id);
  for(const type of ['mousePressed','mouseReleased'])await call('Input.dispatchMouseEvent',{type,...box,button:'left',clickCount:1});
}
async function keepEdit(op,value){
  const {styles,sites,edit_css:css,dial_sites:dialSites}=value.publication;
  awaitingEdit=++nextEdit;
  const applied=await evaluate(`(()=>{const host=document.body?.sessionHost;
    if(self.exactSessionDocument!==${JSON.stringify(documentId)}||!host)return false;
    host.setTokens(${JSON.stringify(styles)},${JSON.stringify(sites)},${awaitingEdit},${JSON.stringify(css)},${JSON.stringify(dialSites)});return true;})()`);
  if(!applied)throw new InputRefusal(op.replace('_','-'),value.name??value.test_id,
    'The document changed before the edit; reopen the page before editing',false);
  if(op==='set_token'){return {token_set:'kept'};}
  return {style_set:'kept'};
}
const documentMoved=error=>/Execution context was destroyed|Cannot find context|Inspected target navigated/.test(error.message);
async function editFrame(record){
  try{
    const frame=await evaluate(`(async()=>{const host=document.body?.sessionHost;
      if(self.exactSessionDocument!==${JSON.stringify(documentId)}||!host)return null;
      const {at}=host.frame();
      if(at.applied===at.presented)return at;
      await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
      return host.frame().at;})()`);
    if(frame)return frame;
  }catch(error){
    if(!documentMoved(error))throw error;
  }
  const [op,value]=Object.entries(record)[0];
  throw new InputRefusal(op.replace('_','-'),value.name??value.test_id,
    'The document changed after the edit; reopen the session at its last checkpoint',false);
}
async function finishEdit(edit,accepted){
  try{
    await evaluate(`if(self.exactSessionDocument===${JSON.stringify(documentId)})
      document.body?.sessionHost?.finishEdit(${edit},${accepted})`);
  }catch(error){if(!documentMoved(error))throw error;}
}
function restoreEdit(message){
  if(message.sessionId!==page||message.method!=='Runtime.bindingCalled'||message.params.name!=='exactSessionRestore')return;
  const edit=Number(message.params.payload);
  if(!Number.isSafeInteger(edit)||edit<=0||edit>nextEdit||edit===awaitingEdit)return;
  finishEdit(edit,edit===acceptedEdit).catch(error=>console.error(error));
}
async function decideEdit(accepted){
  const edit=awaitingEdit;
  if(!edit)throw Error('No reported style edit to acknowledge; reopen the session');
  awaitingEdit=0;
  if(accepted)acceptedEdit=edit;
  await finishEdit(edit,accepted);
}
async function selectNode(candidate){
  if(!booted)return {at,result:{Ok:{selection_read:{Err:'not_mounted'}}}};
  const picked=await evaluate(`(async()=>{
    const host=document.body?.sessionHost;
    if(!host)return null;
    const before=host.selectionRevision();
    if(before.applied!==before.presented)
      await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
    if(document.body?.sessionHost!==host)return null;
    const at=host.selectionRevision();
    if(at.applied!==at.presented)return null;
    const candidate=${JSON.stringify(candidate)};
    const live=self.exactSessionDocument===${JSON.stringify(documentId)};
    const located=live?candidate.site?.here:candidate.site?.launched;
    if(located?.Err)return {at,result:{Ok:{selection_stale:located.Err}}};
    const site=located&&{place:located.Ok,keys:candidate.site.keys};
    const reading=host.selectionNode({target:candidate.target,site});
    if(reading.Ok)reading.Ok.source_revision=live?candidate.source_revision:${JSON.stringify(launchRevision)};
    return {at,result:{Ok:{selection_read:reading}}};
  })()`);
  if(!picked)throw Error('The selected presentation changed; wait for it to present and try select again');
  return picked;
}
function readSelected(host,{expected,property},revision){
  const at=host.selectionRevision();
  if(at.applied!==expected.presented||at.presented!==expected.presented||revision!==expected.source_revision)
    throw Error('The presentation changed while reading the selection; read it again');
  return host.readSelected(expected,property);
}
async function act(record){
  const [op,value]=typeof record==='string'?[record,undefined]:Object.entries(record)[0];
  if(op==='close'){await stop();return 'closed';}
  if(op==='relaunch'){generation++;await fresh();return 'relaunched';}
  if(op==='open'){
    if(!booted){
      const destination=`http://127.0.0.1:${server.address().port}/`;
      await call('Page.navigate',{url:destination});
      const ready=`location.href===${JSON.stringify(destination)}&&!!document.body?.sessionHost`;
      for(let n=0;n<500;n++){
        if(await evaluate(ready))break;
        await new Promise(resolve=>setTimeout(resolve,10));
      }
      documentId=await evaluate(`(${ready})?self.exactSessionDocument:null`);
      if(!documentId)throw Error('The development publication has no session surface; rebuild it with development support');
      booted=true;
    }
    return {opened:await evaluate(`${surface}.open(${JSON.stringify(value)})`)};
  }
  if(!booted){
    if(op==='url')return {url:'/'};
    if(op==='texts')return {texts:[]};
    if(op==='style')return {style:null};
    if(op==='requests')return {requests:[]};
    if(op==='cancelled')return {cancelled:[]};
    if(op==='revisions')return 'revisions';
    throw Error('Open a URL before sending input or a completion');
  }
  if(op==='set_token'||op==='set_style')return keepEdit(op,value);
  const kind=op==='type'?'input':'click',before=(await evaluate(surface+'.frame()')).input?.[kind]?.serial||0;
  switch(op){
    case 'scroll': {
      const position=await input('scroll',value.test_id,value.motion);
      await settle();
      return {scrolled:{position,through:'platform'}};
    }
    case 'style_trace': return {style_trace:await evaluate(`${surface}.styleTrace(${JSON.stringify(value.test_id)},${JSON.stringify(value.property)})`)};
    case 'style': return {style:await evaluate(`${surface}.style(${JSON.stringify(value.test_id)},${JSON.stringify(value.property)})`)};
    case 'press': await inputBox('press',value);break;
    case 'type': {
      await inputBox('type',value.test_id);
      await call('Input.dispatchKeyEvent',{type:'rawKeyDown',key:'a',code:'KeyA',windowsVirtualKeyCode:65,modifiers:process.platform==='darwin'?4:2,commands:['selectAll']});
      await call('Input.dispatchKeyEvent',{type:'keyUp',key:'a',code:'KeyA',windowsVirtualKeyCode:65});
      if(value.text)await call('Input.insertText',{text:value.text});
      else for(const type of ['rawKeyDown','keyUp'])await call('Input.dispatchKeyEvent',{type,key:'Backspace',code:'Backspace',windowsVirtualKeyCode:8});
      break;
    }
    case 'back': {
      const history=await call('Page.getNavigationHistory');
      const previous=history.entries[history.currentIndex-1];
      if(!previous?.url.startsWith(`http://127.0.0.1:${server.address().port}/`))return {input:{verdict:'Accepted',through:{engine:'No previous app entry exists in browser history; no input was dispatched'}}};
      await call('Page.navigateToHistoryEntry',{entryId:previous.id});
      break;
    }
    case 'selected': return evaluate(`(${readSelected})(${surface},${JSON.stringify(value)},
      self.exactSessionDocument===${JSON.stringify(documentId)}?
        ${JSON.stringify(value.source_revision)}:${JSON.stringify(launchRevision)})`);
    case 'inspect': return {inspected:await evaluate(`${surface}.inspect(${JSON.stringify(value)})`)};
    case 'published_site': return evaluate(`({
      published_site:{...${surface}.inspect(${JSON.stringify(value.id)}),
        source_revision:self.exactSessionDocument===${JSON.stringify(documentId)}?
          ${JSON.stringify(value.source_revision)}:${JSON.stringify(launchRevision)}}
    })`);
    case 'state': return {state:await evaluate(`${surface}.state(${JSON.stringify(value)})`)};
    case 'mounted': return {mounted:await evaluate(`${surface}.mounted(${JSON.stringify(value)})`)};
    case 'texts': return {texts:await evaluate(value?`${surface}.texts(${JSON.stringify(value)})`:`(()=>{const out=[];function walk(n){if(n.nodeType===Node.TEXT_NODE){if(n.textContent.trim())out.push(n.textContent);}else if(n.nodeType===Node.ELEMENT_NODE&&!['SCRIPT','STYLE','TEMPLATE'].includes(n.tagName)){if(n.inert||n.hidden||getComputedStyle(n).display==='none')return;if('value' in n)out.push(String(n.value));for(const child of n.childNodes)walk(child);}}walk(document.body);return out;})()`)};
    case 'url': return {url:(await evaluate(surface+'.frame()')).url};
    case 'requests': {
      const frame=await evaluate(surface+'.frame()');
      return {requests:frame.requests.map(w=>({capability:{session,generation,owner:0,ticket:w.ticket,kind:'OneShot'},target:w.target,method:w.method,url:w.url,body:[...Buffer.from(w.body)],headers:w.headers,forced:w.forced}))};
    }
    case 'cancelled': return {cancelled:await evaluate(`${surface}.cancelled()`)};
    case 'reply': {
      const c=value.capability,frame=await settle();
      let verdict=c.session!==session?'WrongSession':c.generation!==generation?'StaleGeneration':undefined;
      if(c.owner!==0||c.kind!=='OneShot'||!frame.capabilities.some(k=>k.ticket===c.ticket))verdict??='UnknownCapability';
      if(verdict)return {replied:verdict};
      const r=value.reply,reply=r.Response?{status:r.Response.status,body:Buffer.from(r.Response.body).toString()}:{kind:r.Failed.kind,message:r.Failed.message};
      return {replied:await evaluate(`${surface}.reply(${c.ticket},${JSON.stringify(reply)})`)};
    }
    case 'revisions': return 'revisions';
    default: throw Error(`Unknown host record ${op}; use the host record interface`);
  }
  const frame=await evaluate(surface+'.frame()');
  if(op!=='back'&&(!frame.input?.[kind]?.trusted||frame.input[kind].serial<=before))throw Error('Input did not take the platform path; dispatch trusted browser input');
  return {input:{verdict:frame.verdict,through:'platform'}};
}
try{
  server=createServer((req,res)=>{
    try{
      const path=req.url.split(/[?#]/)[0].split('/').map(decodeURIComponent);
      const row=routes.find(r=>r.url===req.url)??routes.find(r=>r.head_path&&JSON.stringify(r.url.split('/').map(decodeURIComponent))===JSON.stringify(path))??routes.find(r=>!r.url&&!r.notfound&&r.pattern.split('/').length===path.length&&r.pattern.split('/').every((p,i)=>p.startsWith(':')?!!path[i]:p===path[i]))??routes.find(r=>r.notfound);
      res.setHeader('Content-Type','text/html');res.statusCode=row?.status??(row?200:404);
      if(row?.redirect){res.setHeader('Location',row.redirect);res.end();}
      else res.end(readFileSync(join(site,row?.document??'404.html')));
    }catch(error){res.statusCode=500;res.end(String(error));}
  });
  await new Promise((resolve,reject)=>{server.once('error',reject);server.listen(0,'127.0.0.1',resolve);});
  const {executable,unavailable}=chromium();if(unavailable)throw Error(unavailable);
  browser=spawn(executable,['--headless=new','--remote-debugging-pipe',`--user-data-dir=${join(dir,'profile')}`,'--no-sandbox','--no-first-run','--disable-background-networking','--disable-renderer-backgrounding','--disable-background-timer-throttling','about:blank'],{stdio:['ignore','ignore','ignore','pipe','pipe']});
  exited=new Promise((resolve,reject)=>{browser.once('exit',resolve);browser.once('error',reject);});
  cdp=new Cdp(browser.stdio[3],browser.stdio[4]);
  cdp.listeners.push(restoreEdit);
  await fresh();
  const {port}=server.address();
  writeFileSync(join(dir,'resources.json'),JSON.stringify({holder,port,browser:browser.pid,helper:process.pid,context}));
  emit({port});
  for await(const line of createInterface({input:process.stdin,crlfDelay:Infinity})){
    try{
      const record=JSON.parse(line);
      if(typeof record?.accept_edit==='boolean'){
        await decideEdit(record.accept_edit);
        emit({editAcknowledged:true});
        continue;
      }
      if(record.select_node){emit(await selectNode(record.select_node));continue;}
      const result=await act(record);
      if(result.token_set||result.style_set)at=await editFrame(record);
      else if(booted&&!closing){at=(await evaluate(surface+'.frame()')).at;if(at.applied!==at.presented||record==='back')at=(await settle()).at;}
      emit({at,result:{Ok:result}});
      if(closing)break;
    }catch(error){
      if(awaitingEdit)await decideEdit(false).catch(failure=>console.error(failure));
      if(error instanceof InputRefusal)emit({inputRefusal:error.message,missingInput:error.missing,at});
      else emit({error:String(error),at});
    }
  }
}catch(error){emit({error:String(error)});process.exitCode=1;}
finally{await stop();process.stdin.destroy();}
