import assert from 'node:assert/strict';
import {publication} from '../routes-publication.mjs';
import {siteFor} from '../routes-browser.mjs';
const settle=p=>p.evaluate('new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)))');
const read=p=>p.evaluate(`({url:location.pathname+location.search,heading:document.querySelector('[data-testid=heading]')?.textContent,focus:document.activeElement.tagName,scroll:scrollY,loads:performance.getEntriesByType('navigation').length})`);
async function click(p,id,button='left',modifiers=0){
  const point=await p.evaluate(`(()=>{const n=document.querySelector('[data-testid=${id}]');n.scrollIntoView({block:'center'});const b=n.getBoundingClientRect();return {x:b.x+b.width/2,y:b.y+b.height/2}})()`);
  for(const type of ['mousePressed','mouseReleased'])await p.call('Input.dispatchMouseEvent',{type,...point,button,modifiers,clickCount:1});
  await settle(p);
}
export function linksTests({test,tab}){
  if(!process.env.EXACT_LINKS)return;
  test('routed links and visit state use browser entries',async()=>{
    const sites=JSON.parse(process.env.EXACT_LINKS);
    if(sites.links)await linkCheck(sites.links,tab);
    if(sites.state)await stateCheck(sites.state,tab);
    for(const [name,site]of Object.entries(sites.seeds||{})){
      await assert.rejects(()=>stateCheck(site,tab),e=>e.code==='ERR_ASSERTION');
      console.info('visit state seed refused: '+name);
    }
  },120000);
}
export async function linkCheck(site,tab){
  const server=publication(site);
  return siteFor(server.handler,async origin=>{
    const p=await tab();try{
      await p.navigate(origin+'/');await settle(p);
      assert.equal(await p.evaluate(`document.querySelector('[data-testid=item-link]').getAttribute('href')`),'/items/a','href uses the route table canonical address');
      await p.evaluate(`self.linkDocument=crypto.randomUUID()`);
      const token=await p.evaluate('linkDocument'),documents=server.documents.length;
      await click(p,'item-link');
      assert.equal(await p.evaluate('self.linkDocument'),token,'plain click retains the document');
      assert.equal(server.documents.length,documents,'zero document navigate/reload requests');
      assert.equal((await read(p)).url,'/items/a');assert.equal((await read(p)).heading,'Item');
      for(const [button,modifiers]of [['left',4],['middle',0]]){
        await p.evaluate(`self.modifiedCaptured=false;addEventListener('click',e=>{if(e.metaKey||e.ctrlKey)modifiedCaptured=e.defaultPrevented},{once:true})`);
        await click(p,'about-link',button,modifiers);
        assert.equal((await read(p)).url,'/items/a','modified click stays in the current page');
        assert.equal(await p.evaluate('modifiedCaptured'),false,'modified click is left to the browser');
      }
      const noScript=await tab();try{
        await noScript.call('Emulation.setScriptExecutionDisabled',{value:true});
        await noScript.navigate(origin+'/items/a');
        assert.equal((await read(noScript)).heading,'Item','no-script target document has the same page');
      }finally{await noScript.close();}
      await p.evaluate('scrollTo(0,400)');await settle(p);const scroll=(await read(p)).scroll;
      await click(p,'about-link');await p.evaluate('navigation.back().finished');await settle(p);
      assert.equal((await read(p)).url,'/items/a');assert.equal((await read(p)).scroll,scroll,'Back restores browser scroll');
      assert.equal((await read(p)).focus,'BODY','Back uses document arrival focus');
      assert.deepEqual(p.errors(),[]);
      console.info('LINK_NAVIGATIONS=0 document loads after click');
    }finally{await p.close();}
  });
}
export async function stateCheck(site,tab){
  const server=publication(site);
  return siteFor(server.handler,async origin=>{
    const p=await tab();try{
      await p.call('Page.addScriptToEvaluateOnNewDocument',{source:`self.fetch=()=>new Promise(()=>{})`});
      await p.navigate(origin+'/items/a');await settle(p);
      const state=()=>p.evaluate(`({value:document.querySelector('[data-testid=value]').textContent,entries:navigation.entries().map(e=>e.getState())})`);
      await click(p,'increment');assert.equal((await state()).value,'1');
      await click(p,'next');assert.equal((await state()).value,'0','new visit starts with fresh state');
      await click(p,'increment');await click(p,'increment');assert.equal((await state()).value,'2');
      await p.evaluate('navigation.back().finished');await settle(p);assert.equal((await state()).value,'1','Back restores the first visit');
      await p.evaluate('navigation.forward().finished');await settle(p);assert.equal((await state()).value,'2','Forward restores its visit');
      await p.evaluate('navigation.back().finished');await settle(p);
      const dropped=await p.evaluate('navigation.entries().at(-1).key');
      await click(p,'again');assert.equal((await state()).value,'0','another visit to the same route has no old state');
      assert.equal(await p.evaluate(`navigation.entries().some(e=>e.key===${JSON.stringify(dropped)})`),false,'push after Back drops the unreachable state entry');
      assert.equal(await p.evaluate(`navigation.entries().some(e=>e.getState()?.visitState?.at(-1)===2)`),false,'unreachable visit state is released');
      assert.deepEqual(p.errors(),[]);
    }finally{await p.close();}
  });
}
