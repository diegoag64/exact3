import {createServer} from 'node:http';
import {mkdir} from 'node:fs/promises';
// The same generated schedules and comparison run the control and every mutant.
export function feedTests({test,expect,tab,site,connection}) {
  const ids=['count','pending','failed','error','list','extra-count','extra-pending','extra-failed','extra-error'];
  function response(ticket,outcome,keys=0) {
    if(outcome===8)return {status:200,body:"[]"};
    if(outcome===0){const rows=[['a','b','c'],['a','a','b'],['a','b','a'],['a','a','a']][keys].map((id,i)=>({id,title:`Answer ${ticket}.${i}`}));if(ticket%2)rows.reverse();return {status:200,body:JSON.stringify(rows)};}
    if(outcome<3)return {status:outcome===1?503:200,body:outcome===1?'unavailable':'invalid json'};
    return {kind:['Network','Timeout','Refused','Status','Decode'][outcome-3],message:'scheduled failure',status:outcome===6?503:200,body:outcome===7?'invalid json':''};
  }
  async function compare(schedule,mutate=s=>s) {
    const scenario=Array.isArray(schedule)?null:schedule;
    const payload=scenario?await(await fetch(`${site()}/__product?${Buffer.from(JSON.stringify(scenario)).toString('hex')}`)).json():null;
    if(scenario){if(scenario.nesting===1){expect(payload.html).toBeNull();expect(payload.findings[0].id).toBe('web.static-required');expect(payload.findings[0].message).toBe('resource LoadItem lowering');return;}expect(payload.findings,scenario.name).toEqual([]);schedule=scenario.steps;}
    const expected=payload?.expected??await(await fetch(`${site()}/__feed?${Buffer.from(JSON.stringify(schedule)).toString('hex')}`)).json();
    const original=payload?.html??await(await fetch(`${site()}/feed`)).text();
    const html=mutate(original);
    if(mutate.seed){mutate.applied=html!==original;expect(html,mutate.seed).not.toBe(original);}
    let requests=[],aborts=[];
    const held=new Map();
    const server=createServer((request,res)=>{
      const url=new URL(request.url,'http://localhost');
      if(url.pathname==='/'){res.setHeader('Content-Type','text/html');res.end(html.replaceAll('https://feed.example',origin));return;}
      const index=requests.length;
      requests.push({ticket:index+1,method:request.method,url:`https://feed.example${url.pathname}`,body:''});
      let ended=false;
      res.on('close',()=>{if(!ended){aborts.push(index+1);held.delete(index);}});
      held.set(index,reply=>{ended=true;res.statusCode=reply.status??200;res.setHeader('Cache-Control',scenario?.name.endsWith('word8')?'public, max-age=3600':'no-store');let body=reply.body??'';if(scenario?.name.endsWith('word8')&&reply.status===200){const rows=JSON.parse(body);body=JSON.stringify(rows.map(row=>({...row,requestCount:index+1})));}res.end(body);});
    });
    await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
    const origin=`http://127.0.0.1:${server.address().port}`;
    const page=await tab();
    async function waitFor(expression,label) {
      const deadline=performance.now()+3000;
      while(!await page.evaluate(expression)) {
        if(performance.now()>deadline)throw new Error(`${label}: ${expression}; at=${at}; actual=${JSON.stringify(await page.evaluate('document.body.exact.work'))}; ${JSON.stringify(schedule)}; ${differences.join("\n")}`);
        await Bun.sleep(1);
      }
    }
    await page.call('Page.addScriptToEvaluateOnNewDocument',{source:`self.feedFaults=new Map();self.fetchOptions=[];self.feedCounters=[];self.beforeStyles=null;const fetchOriginal=fetch;self.fetch=(...args)=>{if(!beforeStyles){const n=document.querySelector('[data-testid=count]');const c=getComputedStyle(n);self.beforeStyles=[c.width,c.fontSize,c.display];}fetchOptions.push(args[1]?.cache||'default');return fetchOriginal(...args).then(async response=>{try{const body=await response.clone().json();if(body[0]?.requestCount)feedCounters.push(body[0].requestCount);}catch{}const key=new URL(response.url).pathname,kind=feedFaults.get(key);feedFaults.delete(key);if(kind)throw new DOMException('scheduled failure',kind);return response;});};`});
    let at=0, total=0, aborted=[], failNetwork=false;
    const differences=[];
    const sorted=x=>JSON.stringify(x,(_,v)=>v&&typeof v==='object'&&!Array.isArray(v)?Object.fromEntries(Object.entries(v).sort()):v);
    function equal(actual,expected,label){if(sorted(actual)!==sorted(expected))differences.push(`${label}: actual=${JSON.stringify(actual)} expected=${JSON.stringify(expected)}`);}

    const listener=async m=>{
      if(m.sessionId!==page.sessionId||m.method!=='Fetch.requestPaused')return;
      const {requestId}=m.params;
      await page.call(failNetwork?'Fetch.failRequest':'Fetch.continueRequest',failNetwork?{requestId,errorReason:'ConnectionFailed'}:{requestId});
      failNetwork=false;
    };
    connection().listeners.add(listener);
    await page.call('Fetch.enable',{patterns:[{urlPattern:'*/feed',requestStage:'Response'},{urlPattern:'*/extra',requestStage:'Response'}]});
    async function check(verdict) {
      const target=expected[at++];
      const released=target.released.length;total+=released;
      // Inline activation, press and delivery finish issuance before this checkpoint.
      const issued=await page.evaluate('document.body.exact.work.length');
      if(issued!==released)throw new Error(`work count at frame ${at-1}: ${issued} != ${released}; ${differences.join('\n')}`);
      // Fetch initiation and cancellation are observed on the server, outside the page.
      const deadline=performance.now()+3000;
      while(requests.length<total||aborts.length<aborted.length+target.cancelled.length) {
        if(performance.now()>deadline)throw new Error(`carrier abort/request count: ${JSON.stringify({schedule,requests,aborts,aborted,total,target})}`);
        await Bun.sleep(1);
      }
      aborted.push(...target.cancelled);
      await waitFor(`document.body.exact.deliveries.length===${target.deliveries.length}`,'carrier completion verdict count');
      equal(requests,expected.slice(0,at).flatMap(f=>f.released).map(({forced,...w})=>w),'server requests');
      equal(await page.evaluate('fetchOptions'),expected.slice(0,at).flatMap(f=>f.released).map(w=>w.forced?'reload':'default'),'fetch cache');
      if(scenario){const styles=await page.evaluate(`(()=>{const c=getComputedStyle(document.querySelector('[data-testid=count]'));return [c.width,c.fontSize,c.display]})()`);equal(styles,await page.evaluate('beforeStyles'),'computed style');}
      if(scenario?.name.endsWith('word8'))equal(await page.evaluate('feedCounters'),at===1?[]:[1],'cacheable body request counter');
      expect(aborts,`carrier abort order ${JSON.stringify(schedule)}`).toEqual(aborted);
      const actual=await page.evaluate(`(()=>{const x=document.body.exact;return {verdict:${JSON.stringify(verdict)},released:x.work.splice(0),cancelled:x.cancelled.splice(0),deliveries:x.deliveries.splice(0).map(({ticket,verdict})=>({ticket,verdict})),texts:Object.fromEntries(${JSON.stringify(ids)}.map(id=>[id,document.querySelector('[data-testid="'+id+'"]').textContent]))}})()`);
      // work is a drain; keep an independent issued count in the test.

      for(const w of actual.released)w.url=w.url.replace(origin,'https://feed.example');
      // Compare records by value; map key order is immaterial.
      if(sorted(actual)!==sorted(target))differences.push(`frame ${at-1}: actual=${sorted(actual)} expected=${sorted(target)}`);
      expect(await page.evaluate(`(()=>{const old=self.feedRows||new Map(),rows=new Map(Array.from(document.querySelectorAll('[data-testid^="row-"]'),n=>[n.dataset.k,n]));self.feedRows=rows;return [...rows].every(([key,n])=>!old.has(key)||old.get(key)===n)})()`),'retained row keys preserve DOM identity').toBe(true);
    }
    try {
      await page.navigate(`${origin}/`);
      await check('Accepted');
      for(let step of schedule) {
        if(step.action==='latest'){
          const suffix=step.resource===0?'/feed':'/extra';
          const work=expected.slice(0,at).flatMap(f=>f.released).filter(w=>w.url.endsWith(suffix)).at(-1);
          step=work?{action:'reply',ticket:work.ticket-1,outcome:step.outcome}:{action:'drop'};
        }
        let verdict='Accepted';
        if(['refresh','refreshextra','toggle'].includes(step.action)) {
          await page.evaluate(`document.querySelector('[data-testid="${step.action==='refreshextra'?'refresh-extra':step.action}"]').click()`);
        } else if(step.action==='reply') {
          const reply=response(step.ticket,step.outcome,scenario?.keys??0);
          const pending=await page.evaluate(`document.body.exact.status(${step.ticket})`);
          if(pending==='Pending'&&held.has(step.ticket)&&step.outcome<=8) {
            const delivered=await page.evaluate('document.body.exact.deliveries.length');
            const finish=held.get(step.ticket);held.delete(step.ticket);
            if(step.outcome===4||step.outcome===5)await page.evaluate(`feedFaults.set(new URL(document.body.exact.work[0]?.url||${JSON.stringify(expected.slice(0,at).flatMap(f=>f.released)[step.ticket].url)}).pathname,${JSON.stringify(step.outcome===4?'TimeoutError':'AbortError')})`);
            failNetwork=step.outcome===3;finish(reply);
            await waitFor(`document.body.exact.deliveries.length>${delivered}`,'reply through carrier');
            verdict=await page.evaluate('document.body.exact.deliveries.at(-1).verdict');
          } else {
            verdict=await page.evaluate(`document.body.exact.deliver(document.body.exact.capabilities[${step.ticket}],${JSON.stringify(reply)})`);
          }
        } else if(step.action==='foreign'||step.action==='unknown') {
          verdict=await page.evaluate(`(()=>{const x=document.body.exact,c={...x.capabilities[0],ticket:x.capabilities.length+1};if(${JSON.stringify(step.action)}==='foreign')c.session='foreign';return x.deliver(c,${JSON.stringify(response(0,0))})})()`);
        } else verdict='Dropped';
        await check(verdict);
      }
      if(differences.length)throw new Error(differences.join('\n'));
    } finally {
      connection().listeners.delete(listener);
      await page.close();
      for(const finish of held.values())finish({status:503,body:'closed'});
      server.closeAllConnections();
      await new Promise(resolve=>server.close(resolve));
    }
  }
  async function generated(bound) {
    return (await(await fetch(`${site()}/feed-schedules`)).json()).filter(s=>s.length<=bound);
  }
  test('feed blocking generated schedules agree with the engine',async()=>{
    const schedules=await generated(1),start=performance.now();
    for(const schedule of schedules)await compare(schedule);
    console.info(`feed blocking: ${schedules.length} schedules, ${schedules.reduce((n,s)=>n+s.length+1,0)} steps, ${performance.now()-start} ms`);
  },30000);
  test('feed widened product blocking comparison',async()=>{
    const product=await(await fetch(`${site()}/feed-product`)).json();
    // Closed blocking rule: one non-default axis, plus both gate declaration orders; words 0,1,2,3,6,7,8.
    const selected=product.filter(s=>([s.keys,s.gate,s.nesting,s.style,s.gated===1?0:1].filter(Boolean).length<=1||(s.keys===0&&s.nesting===0&&s.style===0))&&[0,1,2,3,6,7,8].includes(Number(s.name.split('word')[1])));
    const start=performance.now(),failures=[];
    for(const scenario of selected){try{await compare(scenario);}catch(e){failures.push({name:scenario.name,error:String(e)});}}
    console.info(`feed product: ${product.length} schedules, ${product.reduce((n,s)=>n+s.steps.length+1,0)} checkpoints; blocking ${selected.length} in ${performance.now()-start} ms`);
    expect(failures).toEqual([]);
  },120000);
  test('feed reverse declaration gate generated witness',async()=>{
    const product=await(await fetch(`${site()}/feed-product`)).json();
    await compare(product.find(s=>s.keys===0&&s.gate===1&&s.nesting===0&&s.style===0&&s.gated===0&&s.name.endsWith('word0')));
  });
  test('feed relative-style generated witness',async()=>{
    const product=await(await fetch(`${site()}/feed-product`)).json();
    await compare(product.find(s=>s.keys===0&&s.gate===0&&s.nesting===0&&s.style===1&&s.gated===1&&s.name.endsWith('word0')));
  });
  const widenedSeeds=[
    ['row-ordinal',{keys:1},s=>s.replace("return emit(v,id+':'+ordinal)","return emit(v,id)"),undefined],
    ['gate-fixed-point',{gate:1,gated:0},s=>s.replace('}while(changed);','}while(false);'),'frame 0'],
    ['combined-gate',{gate:3,word:2},s=>s.replace('(s0?(!resources[0].pending):s0)','false'),'work count'],
    ['completion-gates',{gate:1},s=>s.replace("gates();render();return 'Accepted'","render();return 'Accepted'"),'work count'],
    ['completion-failure-gates',{gate:2,word:1},s=>s.replace("gates();render();return 'Accepted'","render();return 'Accepted'"),'work count'],
    ['closed-gate',{word:6},s=>s.replace('if(!resource.gate())return;',''),'work count'],
    ['cache-reload',{word:8},s=>s.replace("cache:forced?'reload':'default'","cache:'default'"),'carrier abort/request count'],
    ['numeric-style',{},s=>s.replace('style:"width:100px;"','style:"width:100;"'),'computed style'],
    ['relative-style',{style:1},s=>s.replace('style:"font-size:1rem;"','style:"font-size:1rempx;"'),'computed style'],
  ];
  for(const [name,choices,mutate,refusal] of widenedSeeds)test(`feed seeded widened ${name}`,async()=>{
    const product=await(await fetch(`${site()}/feed-product`)).json();
    const values={keys:0,gate:0,nesting:0,style:0,gated:1,word:0,...choices};
    const scenario=product.find(s=>Object.entries(values).every(([k,v])=>k==='word'?s.name.endsWith('word'+v):s[k]===v));
    expect(scenario,name).toBeDefined();mutate.seed=name;
    await expect(compare(scenario,mutate),name).rejects.toThrow(refusal);
    expect(mutate.applied,name+' mutates the emitted artifact').toBe(true);
    console.info(`feed seed refused: ${name} ${scenario.name}`);
    await compare(scenario);
  },15000);
  test.skipIf(!process.env.EXACT_WEB_FEED_HOURLY)('feed hourly widened product',async()=>{
    const product=await(await fetch(`${site()}/feed-product`)).json(),start=performance.now(),failures=[];
    for(const scenario of product){try{await compare(scenario);}catch(e){failures.push({name:scenario.name,error:String(e)});}}
    console.info(`feed product hourly: ${product.length} schedules, ${product.reduce((n,s)=>n+s.steps.length+1,0)} checkpoints in ${performance.now()-start} ms`);
    if(failures.length){await mkdir('target',{recursive:true});await Bun.write('target/webrt-product-failures.json',JSON.stringify(failures));}
    console.info(`product failures: ${failures.length}; details: target/webrt-product-failures.json`);
    expect(failures.length).toBe(0);
  },3600000);
  test('feed foreign and unknown capabilities agree with the engine',async()=>{
    await compare([{action:'foreign'},{action:'unknown'}]);
  });
  test('feed forced requests match the engine on first ask, waking and refresh',async()=>{
    await compare([{action:'toggle'},{action:'toggle'},{action:'toggle'},{action:'refresh'}]);
  });
  test('feed seeded forced request modes are refused',async()=>{
    const schedule=[{action:'toggle'},{action:'toggle'},{action:'toggle'}];
    await compare(schedule);
    for(const [name,mutate] of [
      ['waking-default',s=>s.replace('ask(index,before[index]===false)','ask(index)')],
      ['first-reload',s=>s.replace("cache:forced?'reload':'default'","cache:'reload'")],
    ]) {
      mutate.seed=name;
      await expect(compare(schedule,mutate),name).rejects.toThrow('fetch cache');
      expect(mutate.applied,name+' mutates the emitted artifact').toBe(true);
      console.info(`feed seed refused: ${name}`);
    }
  });
  const seeds=[
    ['cancelled',s=>s.replace("if(entry.status!=='Pending')return entry.status;","if(entry.status==='Consumed')return entry.status;"),s=>s.length===3&&s[0].action==='toggle'&&s[1].action==='toggle'&&s[2].action==='reply'&&s[2].ticket===1&&s[2].outcome===0],
    ['duplicate',s=>s.replace("if(entry.status!=='Pending')return entry.status;","if(entry.status==='Cancelled')return entry.status;"),s=>s.length===2&&s.every(e=>e.action==='reply'&&e.ticket===0&&e.outcome===0)],
    ['superseded',s=>s.replace("if(entry.status!=='Pending')return entry.status;","if(entry.status!=='Pending'&&!(entry.status==='Cancelled'&&!reply.kind))return entry.status;"),s=>s.length===3&&s[0].action==='refresh'&&s[1].action==='reply'&&s[1].ticket===1&&s[1].outcome===0&&s[2].action==='reply'&&s[2].ticket===0&&s[2].outcome===0],
    ['no-abort',s=>s.replace('entry.controller.abort();','void entry.controller;'),s=>s.length===1&&s[0].action==='refresh'],
    ['failure-kind',s=>s.replace("Network:'offline',Timeout:'timeout'","Network:'offline',Timeout:'offline'"),s=>s.length===1&&s[0].action==='reply'&&s[0].outcome===4],
    ['keyed-row',s=>s.replace('let node=old.get(row.key);','let node=old.get(row.key);if(node){node.remove();node=null;}'),s=>s.length===3&&s[0].action==='reply'&&s[0].ticket===0&&s[0].outcome===0&&s[1].action==='refresh'&&s[2].action==='reply'&&s[2].ticket===1&&s[2].outcome===0],
    ['gate-failure',s=>s.replaceAll('resource.failure=null;resource.failed=false;','void resource.failure;void resource.failed;'),s=>s.length===3&&s[0].action==='toggle'&&s[1].action==='reply'&&s[1].ticket===1&&s[1].outcome===4&&s[2].action==='toggle'],
  ];
  test('feed seeded mutations fail the same generated comparison',async()=>{
    const schedules=await generated(3);
    const failures=[];
    for(const [name,mutate,select] of seeds) {
      const schedule=schedules.find(select);expect(schedule,name).toBeDefined();
      try{await compare(schedule);}catch(error){failures.push({name,control:String(error)});}
      mutate.seed=name;
      await expect(compare(schedule,mutate),name).rejects.toThrow();
      expect(mutate.applied,name+' mutates the emitted artifact').toBe(true);
      console.info(`feed seed refused: ${name} ${JSON.stringify(schedule)}`);
    }
    expect(failures).toEqual([]);
  },60000);
  test.skipIf(!process.env.EXACT_WEB_FEED_HOURLY)('feed hourly all generated schedules through four events',async()=>{
    const schedules=await generated(4),start=performance.now(),failures=[];
    for(const [index,schedule] of schedules.entries()) {
      try{await compare(schedule);}catch(error){failures.push({schedule,error:String(error)});}
      if((index+1)%1000===0)console.info(`feed hourly progress: ${index+1}/${schedules.length}; ${failures.length} failures; ${(performance.now()-start)/1000} s`);
    }
    if(failures.length){await mkdir('target',{recursive:true});await Bun.write('target/webrt-schedule-failures.json',JSON.stringify(failures));}
    console.info(`schedule failures: ${failures.length}; details: target/webrt-schedule-failures.json`);
    console.info(`feed hourly: ${schedules.length} schedules, ${schedules.reduce((n,s)=>n+s.length+1,0)} steps, ${performance.now()-start} ms`);
    expect(failures.length).toBe(0);
  },3600000);
}
