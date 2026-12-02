import vm from 'node:vm';
import assert from 'node:assert/strict';
import {Node} from './saves-hostless.mjs';
import {compareFrame} from './comparison.mjs';

async function compare(p,mutate=s=>s){
  const document={createElement(tag){return new Node(tag,this)}};
  const root=document.body=new Node('body',document);document.currentScript={parentNode:root,parentElement:root,replaceWith(){},remove(){}};
  const fetches=[];
  const context=vm.createContext({document,crypto,console,AbortController,DOMException,addEventListener(){},
    fetch(url,options){fetches.push({url,options});return new Promise((_,reject)=>options.signal.addEventListener('abort',()=>reject(new DOMException('scheduled failure','AbortError'))));}});
  for(const [,script] of mutate(p.html).matchAll(/<script>([\s\S]*?)<\/script>/g))vm.runInContext(script,context);
  const x=root.exact;let at=0,oldRows=new Map();
  async function check(verdict){for(let i=0;i<6;i++)await Promise.resolve();const target=p.expected[at++];
    const actual={verdict,released:x.work.splice(0),cancelled:x.cancelled.splice(0),deliveries:x.deliveries.splice(0).map(({ticket,verdict})=>({ticket,verdict})),texts:Object.fromEntries(p.ids.map(id=>[id,root.querySelector(`[data-testid=${id}]`).textContent]))};
    compareFrame(actual,target,`${p.name} frame ${at-1}`);
    const work=p.expected.slice(0,at).flatMap(f=>f.released);assert.equal(fetches.length,work.length);
    work.forEach((w,i)=>{assert.equal(fetches[i].url,w.url);assert.equal(fetches[i].options.cache,w.forced?'reload':'default');});
    const rows=root.querySelectorAll('[data-testid^=row-]');for(const n of rows)if(oldRows.has(n.dataset.k))assert.equal(n,oldRows.get(n.dataset.k));oldRows=new Map(rows.map(n=>[n.dataset.k,n]));
  }
  await check('Accepted');
  for(let step of p.steps){let verdict='Accepted';
    if(step.action==='latest'){const work=p.expected.slice(0,at).flatMap(f=>f.released).filter(w=>w.url.endsWith(step.resource===0?'/feed':'/extra')).at(-1);step=work?{...step,action:'reply',ticket:work.ticket-1}:{action:'drop'};}
    if(['refresh','refreshextra','toggle'].includes(step.action))root.querySelector(`[data-testid=${step.action==='refreshextra'?'refresh-extra':step.action}]`).click();
    else if(step.action==='reply')verdict=x.deliver(x.capabilities[step.ticket],p.replies[step.ticket]?.[step.outcome]??p.outcomes[step.outcome]);
    else if(step.action==='foreign'||step.action==='unknown'){const c={...x.capabilities[0],ticket:x.capabilities.length+1};if(step.action==='foreign')c.session='foreign';verdict=x.deliver(c,p.outcomes[0]);}
    else verdict='Dropped';
    await check(verdict);
  }
}
const rows=await Bun.stdin.json(),failures=[];let checkpoints=0;
for(const p of rows){try{await compare(p);if(p.seed){const mutant=s=>s.replace('ask(0,true)','ask(0,false)');assert.notEqual(mutant(p.html),p.html);await assert.rejects(compare(p,mutant));console.info('feed hostless seed refused: forced refresh');}checkpoints+=p.expected.length;}catch(e){failures.push({name:p.name,error:String(e),actual:e.actual,expected:e.expected});}}
console.log(JSON.stringify({schedules:rows.length,checkpoints,failures}));if(failures.length)process.exitCode=1;
