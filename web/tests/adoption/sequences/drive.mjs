import {serve} from './server.mjs';

const editor=k=>k==='text'||k==='password';
async function perform(page,shape,a) {
  const [name,i,v]=a;
  await page.evaluate(a=>window.beforeAct(a,a[0]==='silent'),a);
  const field=page.getByTestId('f'+i);
  if(name==='save'||name==='clear'||name==='button'||name==='tap'||name==='check'){
    let locator;
    if(name==='tap')locator=field;
    else if(name==='check')locator=shape.controls[i][0]==='label'?page.getByTestId('l'+i):field;
    else locator=name==='button'?page.getByTestId('native-sender'):page.getByTestId(name);
    // Browser input at the node, including label forwarding and submit defaults.
    const hit=()=>locator.evaluate(node=>{
      node.scrollIntoView({block:'nearest'});
      const b=node.getBoundingClientRect();
      for(const y of [.5,.25,.75])for(const x of [.5,.1,.9]){
        const left=b.left+b.width*x,top=b.top+b.height*y;
        if(node.contains(document.elementFromPoint(left,top)))return [left,top];
      }
      throw Error('Cannot hit '+node.dataset.testid);
    });
    await page.mouse.move(...await hit());
    await page.mouse.down();
    // A reader may change the layout while the pointer is down.
    await page.mouse.move(...await hit());
    await page.mouse.up();
    if(name==='tap'&&shape.controls[i][0]==='select')await field.press('Escape');
  }else if(name==='assign'){
    await page.evaluate(([i,values])=>window.assignBatch(i,values),[i,v]);
  }else if(name==='enter'){
    const index=shape.controls.findIndex(([k])=>editor(k));
    await page.getByTestId('f'+index).press('Enter');
  }else if(name==='type'||name==='silent'){
    if(name==='silent'&&(v==='x'||v===''||await field.inputValue()===v))
      await page.evaluate(([i,v])=>window.assignBatch(i,[v]),[i,v]);
    else {
      const current=await field.inputValue();
      if(v===''&&current==='')await field.press('Backspace');
      else{
        // Re-entering the same text erases and types it. Both edits reach the browser.
        if(current===v)await field.fill('',{force:true});
        await field.fill(v,{force:true});
      }
    }
  }else if(name==='start'){
    await field.evaluate((n,[i,value])=>{
      n.focus();n.dispatchEvent(new CompositionEvent('compositionstart',{bubbles:true}));
      if(n.value!==value){
        window.assignSilently(i,value);n.dispatchEvent(new InputEvent('input',{bubbles:true,isComposing:true,data:value}));
      }

    },[i,v]);
  }else if(name==='end'){
    await field.evaluate(n=>n.dispatchEvent(new CompositionEvent('compositionend',{bubbles:true,data:n.value})));
  }else if(name==='pointer'){
    // Expose the native option boxes to the pointer within the viewport.
    await field.evaluate(n=>{n.size=n.options.length;});
    await field.locator('option[value="'+['a','b','c'][v]+'"]').click({force:true});
    await field.evaluate(n=>{n.removeAttribute('size');});
  }else await field.press(['Home','ArrowRight','End'][v]);
  await page.evaluate(()=>window.afterAct());
}
const wait=async(page,fn,arg)=>{const h=await page.waitForFunction(fn,arg,{polling:10,timeout:15000});await h.dispose();};
export async function drive(page,dir,shape,row,mutate,ordinary=false) {
  const site=serve(dir,shape,row,mutate,ordinary);
  try{
    await page.goto(site.url,{waitUntil:'commit'});
    await wait(page,()=>!!window.observation);
    if(row.back==='recreated'){
      await page.waitForLoadState();
      await wait(page,()=>window.arrived);
      for(const [i,[k,r]] of shape.controls.entries()){
        if(!r||row.quietDeparture)continue;
        await perform(page,shape,editor(k)?['type',i,'z']:k==='select'?['key',i,2]:
          k==='range'?['key',i,2]:['check',i]);
      }
      site.save(await page.evaluate(()=>window.readFrame().shown));
      await page.evaluate(()=>{sessionStorage.returning='1';});
      await page.goto(site.url+'outside');
      await page.goBack({waitUntil:'commit'});
      await wait(page,()=>!!window.observation);
    }
    if(row.image){
      let timer;
      await Promise.race([site.requested,new Promise((_,fail)=>{timer=setTimeout(()=>fail(Error('Held image was not requested')),15000);})])
        .finally(()=>clearTimeout(timer));
    }
    const split=Math.max(row.arrive,row.split), resume=row.back==='retained'?(row.resume??row.acts.length):row.acts.length;
    for(let i=0;i<row.arrive;i++)await perform(page,shape,row.acts[i]);
    site.release();
    await wait(page,()=>window.arrived);
    // A reference comparison needs the same native inputs on both publications.
    // Finish unheld parse and image work before driving another browser task.
    const paced=ordinary&&row.back==='recreated';
    if(paced)await page.evaluate(()=>new Promise(done=>setTimeout(done)));
    if(paced&&!row.tail){
      site.finish();
      await wait(page,()=>!!window.observation.phases.timer2);
      if(!row.image)await wait(page,()=>!!window.observation.phases.show);
    }
    for(let i=row.arrive;i<split;i++)await perform(page,shape,row.acts[i]);
    if(paced){
      await page.evaluate(()=>window.advanceBound('bound'));
      await page.evaluate(()=>window.advanceBound('afterBound'));
    }
    if(row.wake==='bound')await wait(page,()=>!!window.observation.phases.afterBound);
    site.finish();
    if(row.wake==='show')site.show();
    const phase={parsed:'dom',bound:'timer2'}[row.wake]??row.wake;
    await wait(page,n=>!!window.observation.phases[n],phase);
    for(let i=split;i<resume;i++)await perform(page,shape,row.acts[i]);
    site.show();await page.waitForLoadState();
    await wait(page,()=>!!window.observation.phases.timer2&&window.observation.persisted!==undefined);
    if(row.back==='recreated'&&row.restore==='afterBound'||row.back==='recreated'&&row.restore==='bound'){
      await wait(page,()=>!!window.observation.phases.afterBound);
    }
    if(row.back==='retained'){
      await page.evaluate(()=>{sessionStorage.returning='1';});
      await page.goto(site.url+'outside');
      await page.evaluate(()=>setTimeout(()=>history.back()));
      async function receive(reply,missing){
        let timer;
        const data=await Promise.race([reply,new Promise(resolve=>{timer=setTimeout(()=>resolve(null),10000);})])
          .finally(()=>clearTimeout(timer));
        if(!data)throw Error(missing);
        return JSON.parse(data);
      }
      const frame=await receive(site.returned,'Missing retained pageshow');
      if(!frame.persisted)throw Error('Traversal did not retain the entry');
      if(resume===row.acts.length)return frame;
      // A cached document need not commit a new automation execution context.
      await page.mouse.click(...frame.resumePoint);
      if(row.acts[resume][0]==='enter')await page.keyboard.press('Enter');
      return await receive(site.resumed,'Missing gesture after retained pageshow');
    }
    return await page.evaluate(()=>window.readFrame());
  }finally{site.close();}
}
