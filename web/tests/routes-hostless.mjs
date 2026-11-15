import {compareFrame} from './comparison.mjs';

export const variants = Object.freeze({
  'dedupe-url':'repeated-push','replace-push':'replace-tail','reset-state':'counter-back',
  'form-query':'plus','strip-reserved':'reserved','revive-request':'return-A-old-first',
  'early-history':'refused-live','url-only-gates':'gate-delivery','queue-refresh':'closed-refresh',
  'old-save-refresh':'newest-save','previous-screen':'overlay',
});
// Test-only carrier. It owns no production path and reads no expected frame.
export function naiveCarrier(p, variant='') {
  const notes=p.scenario.subject==='apps/notes', gates=p.scenario.subject.endsWith('/gates');
  let next=0,stack=[],ahead=[],url=p.scenario.entry,count=0,draft='',draftOf='',queued=false,save=null;
  const answers=new Map(),failures=new Set();const requests=[],retired=new Set(),spent=new Set(),deliveries=[];let current=null,dependent=null,removed=[];
  const route=u=>u.startsWith('/items/')?'item':u.startsWith('/notes/')?'note':u.startsWith('/about')?'about':'home';
  const identity=u=>['item','note'].includes(route(u))?u.split('?')[0].split('/').at(-1):'';
  const fail=(reason,detail,fix)=>{throw {status:reason==='UnknownRoute'?404:400,refusal:{reason,detail,fix}};};
  function canonical(raw,outside=false) {
    const [path,query='']=raw.split('?'),values=new Map(),declared=notes?[]:['q','sort'];
    for(const pair of query.split('&').filter(Boolean)) {
      const [k,...rest]=pair.split('=');let key;try{key=decodeURIComponent(k);}catch{if(outside)continue;throw Error('bad name');}
      if(outside&&!declared.includes(key)&&(!key.startsWith('_')||variant==='strip-reserved'))continue;
      if(!rest.length)fail('Syntax',pair,'write each query parameter as name=value');
      if(!declared.includes(key))fail('UnknownParameter',key,'use a parameter declared on this destination');
      if(values.has(key))fail('Duplicate',key,'supply each parameter exactly once');
      values.set(key,decodeURIComponent(rest.join('=').replaceAll('+',variant==='form-query'?' ':'+')));
    }
    const encoded=[...values].sort().map(([k,v])=>`${encodeURIComponent(k)}=${encodeURIComponent(v)}`).join('&');
    return path+(encoded?'?'+encoded:'');
  }
  let entry;try{url=canonical(url,true);entry={status:200,url};}catch(e){return [{entry:e,url}];}
  const mint=u=>({id:next++,url:u});stack=[mint('/')];if(url.split('?')[0]==='/')stack[0].url=url;else stack.push(mint(url));
  const issue=(u,method='GET')=>{const w={ticket:requests.length+1,method,url:u,headers:method==='PATCH'?[['Accept','application/json'],['Content-Type','application/json']]:[['Accept','application/json']],body:method==='PATCH'?JSON.stringify({id:identity(url),title:draftOf===identity(url)?draft:''}):'',forced:false};requests.push(w);return w.ticket;};
  if(notes)issue('https://notes.example/notes');
  let oldIdentity='';const seen=new Set();
  function settle(force=false) {
    const id=identity(url);
    if(id!==oldIdentity||force) {
      if(current&&!spent.has(current))retired.add(current);
      current=id?issue(`https://${notes?'notes':'routes'}.example/${notes?'notes':'items'}/${id}`):null;oldIdentity=id;if(id){requests.at(-1).forced=seen.has(id)||force;seen.add(id);}
      if(id&&queued&&variant==='queue-refresh'){issue(`https://routes.example/items/${id}`);queued=false;}
    }
    if(gates) {
      const pending=current&&!spent.has(current)&&!retired.has(current);
      if(pending&&!dependent)dependent=issue('https://routes.example/items/dependent');
      if(!pending&&dependent){retired.add(dependent);dependent=null;}
    }
  }
  settle();
  function snapshot(previous=url) {
    return {entry,url,title:notes?'Notes':gates?'Route gates':'Routes',visits:stack.map(e=>[e.id,e.url]),visit:stack.at(-1).id,removed,
      heading:notes?'':route(url)==='home'?'Home':route(url)==='about'?'About':answers.get(identity(url))??'',pending:notes||route(url)!=='item'?'':String(!!current&&!spent.has(current)&&!retired.has(current)),failed:notes||route(url)!=='item'?'':String(failures.has(identity(url))),count:notes||route(url)!=='item'?'':String(count),value:notes?(draftOf===identity(url)?draft:''):'',
      visible:variant==='previous-screen'?route(previous):route(url),requests:structuredClone(requests),cancelled:[...retired].sort((a,b)=>a-b),deliveries:structuredClone(deliveries)};
  }
  const frames=[snapshot()];
  for(const s of p.steps) {
    const previous=url,oldStack=stack.slice();removed=[];
    if(['push','replace','go','open'].includes(s.op)) {
      let dest;try{dest=canonical(s.url);}catch{if(variant==='early-history')url=s.url;frames.push(snapshot(previous));continue;}
      if(s.op==='replace'&&variant!=='replace-push') {
        if(stack.length>1||route(dest)===route(stack[0].url))stack[stack.length-1]={...stack.at(-1),url:dest};
      }else if(s.op==='open') {stack=[stack[0]];if(dest!=='/')stack.push(mint(dest));ahead=[];}
      else if(s.op==='go'||variant==='dedupe-url') {
        const at=stack.findLastIndex(e=>e.url===dest);if(at>=0){ahead.push(...stack.slice(at+1).reverse().map(e=>e.url));stack=stack.slice(0,at+1);}else{stack.push(mint(dest));ahead=[];}
      }else if(stack.at(-1).url!==dest){stack.push(mint(dest));ahead=[];}
      url=stack.at(-1).url;if(variant==='reset-state'){count=0;draft='';}
      settle();
    }else if(s.op==='back') {if(stack.length>1){ahead.push(stack.pop().url);url=stack.at(-1).url;settle();}}
    else if(s.op==='forward') {if(ahead.length){const dest=ahead.pop(),at=stack.findLastIndex(e=>e.url===dest);stack=at>=0?stack.slice(0,at+1):[...stack,mint(dest)];url=dest;settle();}}
    else if(s.op==='increment')count++;
    else if(s.op==='edit'){draft=s.value;draftOf=identity(url);}
    else if(s.op==='refresh'){if(identity(url))settle(true);else queued=true;}
    else if(s.op==='save'){if(save&&!spent.has(save))retired.add(save);save=issue(`https://${notes?'notes':'routes'}.example/${notes?'notes':'items'}/${identity(url)}`,notes?'PATCH':'GET');}
    else if(s.op==='reply') {
      let verdict=spent.has(s.ticket)?'Consumed':retired.has(s.ticket)?'Cancelled':'Accepted';
      if(variant==='revive-request'&&retired.has(s.ticket)&&requests[s.ticket-1]?.url.endsWith('/'+identity(url)))verdict='Accepted';
      deliveries.push({ticket:s.ticket,verdict});if(variant==='old-save-refresh'&&requests[s.ticket-1]?.method==='PATCH')queued=true;
      if(verdict==='Accepted'){spent.add(s.ticket);if(s.status!==undefined&&s.status!==200)failures.add(identity(url));else answers.set(identity(url),'Answer '+s.ticket);if(variant!=='url-only-gates')settle();if(s.ticket===save||variant==='old-save-refresh'&&requests[s.ticket-1]?.method==='PATCH')queued=true;}
    }else if(s.op==='land'&&queued){issue(`https://${notes?'notes':'routes'}.example/${notes?'notes':'items/'+identity(url)}`);queued=false;}
    removed=oldStack.filter(e=>!stack.some(n=>n.id===e.id)).map(e=>e.id);frames.push(snapshot(previous));
  }return frames;
}
export function compareNaive(p,variant='',observe=p.observe) {
  if(p.unavailable)throw Error(`reference unavailable: ${p.unavailable}`);
  const frames=naiveCarrier(p,variant);
  const project=f=>observe?.length?Object.fromEntries(observe.map(k=>[k,f[k]])):f;
  compareFrame(frames.map(project),p.expected.map(project),`${p.name} ${variant||'honest'}`);return frames;
}
export async function compareRoutesHostless(p) {return compareNaive(p);}
if(import.meta.main){
  const start=performance.now(),failures=[];const payloads=await Bun.stdin.json();
  for(const p of payloads){try{compareNaive(p);}catch(e){const fields=new Set();for(let i=0;i<(e.expected?.length??0);i++)for(const k of Object.keys(e.expected[i]))if(JSON.stringify(e.actual?.[i]?.[k])!==JSON.stringify(e.expected[i][k]))fields.add(k);failures.push({coordinate:p.name,entry:p.scenario.entry,fields:[...fields],error:String(e).split('\n')[0]});}}
  console.info(JSON.stringify({coordinates:payloads.length,milliseconds:performance.now()-start,honestNaiveFailures:failures}));
  // This tier qualifies the comparison, never the naive carrier as a routing runtime.
  if(!payloads.length)throw Error('empty routes product');
}
