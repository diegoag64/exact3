import {test,expect} from 'bun:test';
import {mkdtempSync,readFileSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
const root=resolve(import.meta.dir,'../..');

async function command(args){const p=Bun.spawn(args,{cwd:root,stdout:'pipe',stderr:'inherit'}),out=await new Response(p.stdout).text();expect(await p.exited,out).toBe(0);return out;}
const injected=`let now=0,serial=0;const queue=new Map(),stale=[];globalThis.exactClock={now:()=>now,set:(f,delay)=>{const id=++serial;queue.set(id,{f,at:now+delay});return id;},clear:id=>{if(queue.has(id))stale.push(queue.get(id));queue.delete(id);}};globalThis.advance=at=>{for(;;){const next=[...queue].filter(([,x])=>x.at<=at).sort((a,b)=>a[1].at-b[1].at||a[0]-b[0])[0];if(!next)break;now=next[1].at;queue.delete(next[0]);next[1].f();}now=at;};globalThis.staleFire=()=>{for(const x of stale.splice(0))x.f();};const nativeFetch=fetch;globalThis.barrier=()=>nativeFetch('/barrier');globalThis.fetch=(url,options)=>nativeFetch('/record/'+new URL(url).pathname.split('/').at(-1),options);`;

test('clock browser deadlines match the runner and refuse behavioral seeds',async()=>{
  const dir=mkdtempSync(resolve(tmpdir(),'exact-clock-'));let browser,server;
  try {
    await command(['cargo','run','-q','-p','exact-static-web','--','build','apps/web-fixture/clock','--out',resolve(dir,'site'),'--json']);
    const original=readFileSync(resolve(dir,'site/index.html'),'utf8');let html=original,requests=[];
    server=Bun.serve({port:0,fetch(req){const path=new URL(req.url).pathname;if(path.startsWith('/record/')){requests.push({at:null,text:decodeURIComponent(path.slice(8))});return Response.json([]);}return new Response(html,{headers:{'content-type':'text/html'}});}});
    browser=await cdpBrowser();
    async function compare(mutate=s=>s,retirement='route'){html=mutate(original);requests=[];const {targetId,sessionId}=await browser.page();const call=(m,p)=>browser.cdp.send(m,p,sessionId);
      const evaluate=async expression=>{const r=await call('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
      const snapshots=[];const capture=async()=>{await evaluate("barrier()");snapshots.push(requests.map(r=>r.text));};
      try{await call('Page.enable');await call('Page.addScriptToEvaluateOnNewDocument',{source:injected});await call('Page.navigate',{url:server.url.href});
        for(let n=0;n<100&&!await evaluate("!!document.querySelector('[data-testid=search]')?.oninput");n++)await new Promise(r=>setTimeout(r,10));
        expect(await evaluate("document.querySelector('[data-testid=literal]').textContent")).toBe('const session= prepared=view(); hidden=true;');
        await evaluate("document.querySelector('[data-testid=search]').focus()");
        const type=async text=>{await call('Input.insertText',{text});expect(await evaluate('queue.size')).toBe(1);};
        await type('a');await evaluate('advance(50)');await type('b');await evaluate('advance(100)');await type('c');await evaluate('advance(399)');await capture();
        await evaluate('advance(400)');await capture();
        await evaluate('advance(500)');await type('d');await evaluate('advance(700)');await type('e');await evaluate('advance(800);staleFire()');await capture();
        await evaluate('advance(1000)');await capture();
        await evaluate('advance(1100)');await type('f');await evaluate((retirement==='route'?"document.querySelector('[data-testid=leave]').click();":retirement==='page'?"dispatchEvent(new PageTransitionEvent('pagehide'));":"document.body.remove();")+"advance(100000);staleFire()");await capture();
        expect(snapshots).toEqual([[],['abc'],['abc'],['abc','abcde'],['abc','abcde']]);
        return snapshots;
      }finally{await browser.cdp.send('Target.closeTarget',{targetId});}
    }
    const actual=await compare();
    await compare(s=>s,'page');await compare(s=>s,'mount');
    const trace=await command(['cargo','test','-q','-p','exact-static-web','--test','clock','clock_runner_trace','--','--nocapture']);
    expect(actual).toEqual(JSON.parse(/CLOCK_TRACE=(.*)/.exec(trace)[1]));
    const seeds=[
      ['fires every keystroke',s=>s.replace('n+t.d','n')],
      ['fires after retirement',s=>s.replace('if(k!==t.k)', 'if(k!==null&&k!==t.k)')],
      ['never cancels on rearm',s=>s.replace('c.clear(h);','')],
      ['admits without helper',s=>s.replace(/const T=[\s\S]*?const session=/,'const session=')],
    ];
    for(const [name,mutate]of seeds){expect(mutate(original),name+' must mutate emitted code').not.toBe(original);await expect(compare(mutate),name).rejects.toThrow();console.info('clock seed refused: '+name);}
    const detached=s=>s.replace('||!r.isConnected','');
    expect(detached(original),'detached owner must mutate emitted code').not.toBe(original);
    await expect(compare(detached,'mount'),'detached owner').rejects.toThrow();
    console.info('clock seed refused: detached owner');
    console.info('clock web/runner: '+JSON.stringify(actual));
  }finally{await browser?.close();server?.stop(true);rmSync(dir,{recursive:true,force:true});}
},120000);
