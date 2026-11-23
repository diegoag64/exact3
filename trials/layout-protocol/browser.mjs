import {readFileSync,writeFileSync,mkdirSync,mkdtempSync,rmSync,readdirSync,existsSync} from 'node:fs';
import {resolve,join} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {publish} from './publish.mjs';
import {observe,wrong} from './geometry.mjs';
const here=import.meta.dir,root=resolve(here,'../..');
const output=join(root,'target/layout-protocol-output');
export function readTask(id){const dir=join(here,'tasks',id),task=JSON.parse(readFileSync(join(dir,'task.json')));if(typeof task.conditions==='string')task.conditions=JSON.parse(readFileSync(resolve(dir,task.conditions)));return task;}
export const seeds=['clipped-text','one-width-overflow','mirrored-direction','missing-element','unreachable-control','squeezed-content'];
export function conditionsOf(task){
 const c=task.conditions;
 if(JSON.stringify(c.widths)!=='[320,390,768,1280]'||JSON.stringify(c.root_font_px)!=='[16,53]'||JSON.stringify(c.directions)!=='["ltr","rtl"]'||c.height!==844)throw Error('the fixed web conditions changed');
 return c.widths.flatMap(width=>c.root_font_px.flatMap(font=>c.directions.map(direction=>({width,font,direction}))));
}
export async function run(tasks,{record=false,publisher=publish}={}){
 mkdirSync(output,{recursive:true});
 const out=mkdtempSync(join(output,'layout-web-')),failures=[],readings=[];
 let browser,send,evaluate,currentSite;
 const server=Bun.serve({port:0,fetch(req){const url=new URL(req.url);let path=decodeURIComponent(url.pathname);if(path==='/')path='/index.html';return new Response(Bun.file(join(currentSite,path)),{headers:{'Content-Type':path.endsWith('.html')?'text/html':path.endsWith('.js')?'text/javascript':'application/octet-stream','Cache-Control':'no-store'}});}});
 async function launch(){
  if(browser)return;
  browser=await cdpBrowser();const {sessionId}=await browser.page('about:blank');
  send=(method,params={})=>browser.cdp.send(method,params,sessionId,120000);
  evaluate=async expression=>{const r=await send('Runtime.evaluate',{expression,returnByValue:true,awaitPromise:true});if(r.exceptionDetails)throw Error(JSON.stringify(r.exceptionDetails));return r.result.value;};
  await send('Page.enable');await send('Accessibility.enable');
 }
 async function load(condition){
  const {width,font,direction}=condition;
      await send('Emulation.setDeviceMetricsOverride',{width,height:844,deviceScaleFactor:1,mobile:false});
      const url=`http://127.0.0.1:${server.port}/`;
      const {loaderId}=await send('Page.navigate',{url});
      let ready=false;for(let i=0;i<300;i++){const {frameTree}=await send('Page.getFrameTree');ready=frameTree.frame.loaderId===loaderId&&await evaluate(`location.href===${JSON.stringify(url)}&&!!document.body?.sessionHost`).catch(()=>false);if(ready)break;await Bun.sleep(10);}if(!ready)throw Error('the requested publication session surface did not become ready');
      await evaluate(`document.documentElement.dir=${JSON.stringify(direction)};document.documentElement.style.fontSize=${JSON.stringify(font+'px')};new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))`);
 }
 const message=e=>String(e.message??e).replaceAll(root,'<repo>');
 try{
  if(!tasks.length)failures.push({failure:'no task was selected'});
  for(const task of tasks){
   const id=task.id,rejects=Object.fromEntries(seeds.map(s=>[s,0]));let compared=0;let conditions;
   try{conditions=conditionsOf(task);}catch(error){failures.push({task:id,failure:message(error)});continue;}
   for(const arm of ['C','D'])for(const content of ['shown','held_out']){
    try{currentSite=publisher(task,arm,content,join(out,`${id}-${arm}-${content}`));await launch();}
    catch(error){failures.push({task:id,arm,content,failure:message(error)});continue;}
    for(const condition of conditions){
     const {width,font,direction}=condition;
     try{
      await load(condition);const result=await evaluate(`(${observe})(${JSON.stringify(task)},${JSON.stringify(condition)})`);
      const delivered=await evaluate(`(()=>{const w=document.createTreeWalker(document.body,NodeFilter.SHOW_TEXT),texts=[];let n;while(n=w.nextNode())if(!['SCRIPT','STYLE','TEMPLATE'].includes(n.parentElement?.tagName))texts.push(n.textContent);return {text:texts.join(' '),labels:[...document.querySelectorAll('[aria-label]')].map(n=>n.getAttribute('aria-label')).join(' '),width:innerWidth,font:parseFloat(getComputedStyle(document.documentElement).fontSize),direction:getComputedStyle(document.documentElement).direction};})()`);
      if(delivered.width!==width||delivered.font!==font||delivered.direction!==direction)result.failures.push('the requested environment was not applied');
      for(const [name,value]of Object.entries(task.content[content]))if(!delivered.text.includes(value)&&!delivered.labels.includes(value))result.failures.push(`content ${name} was not delivered`);
      const ax=await send('Accessibility.getFullAXTree');
      if(!ax.nodes.some(n=>['button','link','textbox','combobox'].includes(n.role?.value)&&!n.ignored))result.failures.push('external accessibility tree has no control');
      if(result.frame.verdict!=='Accepted')result.failures.push('the publication refused its generated input');
      if(result.frame.at.applied!==result.frame.at.presented)result.failures.push('frame is not presented');
      for(const failure of result.failures)failures.push({task:id,arm,content,...condition,failure,observed:result.boxes});
      compared++;
      if(arm==='C'&&content==='shown'&&font===16&&direction==='ltr'){
       const dir=join(here,'tasks',id,'screenshots'),file=join(dir,`${width}.png`);
       if(record){const shot=await send('Page.captureScreenshot',{format:'png',captureBeyondViewport:false});mkdirSync(dir,{recursive:true});writeFileSync(file,Buffer.from(shot.data,'base64'));}
       else if(!existsSync(file))failures.push({task:id,failure:`missing reference screenshot ${width}`});
      }
      if(arm==='C'&&content==='shown'&&width===320&&font===16&&direction==='ltr')for(const floor of task.acceptance_floor??[]){
       await load(condition);
       await evaluate(`[...document.querySelectorAll(${JSON.stringify(floor.selector)})].slice(${floor.minimum-1}).forEach(n=>n.remove())`);
       const lost=await evaluate(`(${observe})(${JSON.stringify(task)},${JSON.stringify(condition)})`);
       if(!lost.failures.includes(`generated content accepted: ${floor.selector}`))failures.push({task:id,failure:'generator check accepted a missing row'});
      }
      if(arm==='C'&&content==='held_out')for(const seed of seeds){
       await load(condition);await evaluate(`(${wrong})(${JSON.stringify(task)},${JSON.stringify(condition)},${JSON.stringify(seed)})`);
       const verdict=await evaluate(`(${observe})(${JSON.stringify(task)},${JSON.stringify(condition)})`);
       if(verdict.failures.length)rejects[seed]++;
      }
     }catch(error){failures.push({task:id,arm,content,...condition,failure:message(error)});}
    }
   }
   const brokenMasks={};
   if(task.broken){
    for(const arm of ['C','D'])for(const content of ['shown','held_out']){
     const key=`${arm}/${content}`;brokenMasks[key]=[];
     try{currentSite=publisher(task,arm,content,join(out,`${id}-broken-${arm}-${content}`),{broken:true});await launch();}
     catch(error){failures.push({task:id,arm,content,failure:`broken publication: ${message(error)}`});continue;}
     for(const condition of conditions){
      try{
       await load(condition);const result=await evaluate(`(${observe})(${JSON.stringify(task)},${JSON.stringify(condition)})`);
       const symptom=JSON.stringify(task.relations[task.repair_relation_index]);
       const bad=result.failures.includes(symptom);brokenMasks[key].push(bad);
       if(record&&content==='shown'&&condition.width===390&&condition.font===16&&condition.direction==='ltr'){
        const shot=await send('Page.captureScreenshot',{format:'png',captureBeyondViewport:false});const dir=join(here,'tasks',id,'screenshots');mkdirSync(dir,{recursive:true});writeFileSync(join(dir,`broken-${arm}.png`),Buffer.from(shot.data,'base64'));
       }
      }catch(error){failures.push({task:id,arm,content,...condition,failure:`broken condition: ${message(error)}`});}
     }
    }
    for(const content of ['shown','held_out']){
     const c=brokenMasks[`C/${content}`],d=brokenMasks[`D/${content}`];
     if(c.length!==16||d.length!==16||!c.some(Boolean)||JSON.stringify(c)!==JSON.stringify(d))failures.push({task:id,failure:`broken ${content} does not show the same symptom in both sets`});
    }
   }
   if(compared!==64)failures.push({task:id,failure:`accepted ${compared} reference cases; required 64`});
   for(const [seed,count]of Object.entries(rejects))if(count===0)failures.push({task:id,failure:`grader accepted ${seed}`});
   readings.push({task:id,conditions:compared,references_per_arm:compared/2,rejected_seeds:rejects,ios:'pending',...(task.broken?{broken_symptoms:brokenMasks}:{}),validated:!failures.some(f=>f.task===id)});
  }
 }finally{await browser?.close();server.stop(true);rmSync(out,{recursive:true,force:true});}
 return {readings,failures};
}
if(import.meta.main){
 const ids=process.argv.slice(2);const tasks=(ids.length?ids:readdirSync(join(here,'tasks')).filter(id=>existsSync(join(here,'tasks',id,'task.json'))&&JSON.parse(readFileSync(join(here,'tasks',id,'task.json'))).status==='web-ready')).map(readTask);
 const result=await run(tasks,{record:process.env.LAYOUT_RECORD==='1'});
 const set=JSON.parse(readFileSync(join(here,'tasks.json')));result.coverage={finished:set.tasks.filter(t=>readTask(t.id).status==='web-ready').length,total:30,pending:set.tasks.filter(t=>readTask(t.id).status!=='web-ready').map(t=>t.id)};
 writeFileSync(join(output,'browser-reading.json'),JSON.stringify(result,null,2)+'\n');console.log(JSON.stringify(result,null,2));if(result.failures.length)process.exitCode=1;
}
