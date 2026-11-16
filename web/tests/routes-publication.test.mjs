import {test} from 'bun:test';
import assert from 'node:assert/strict';
import {mkdtempSync,writeFileSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {publication,documentFor} from './routes-publication.mjs';
import {siteFor} from './routes-browser.mjs';
test('routes table serves pattern documents and refuses a root fallback',async()=>{
  const site=mkdtempSync(join(tmpdir(),'exact-publication-'));
  const rows=[{pattern:'/',document:'index.html'},{pattern:'/items/:id',document:'item.html'},{pattern:'/%61bout',redirect:'/about',status:308}];
  for(const [name,body]of Object.entries({'routes.json':JSON.stringify(rows),'index.html':'Home','item.html':'Item','404.html':'Missing'}))writeFileSync(join(site,name),body);
  async function compare(select){
    const server=publication(site,select);
    await siteFor(server.handler,async origin=>{
      for(const [path,status,body]of [['/',200,'Home'],['/items/a',200,'Item'],['/items/b',200,'Item'],['/unknown',404,'Missing']]){
        const response=await fetch(origin+path);assert.equal(response.status,status,path);assert.equal(await response.text(),body,path);
      }
      const redirect=await fetch(origin+'/%61bout',{redirect:'manual'});assert.equal(redirect.status,308);assert.equal(redirect.headers.get('location'),'/about');
    });
  }
  try{await compare(documentFor);await assert.rejects(()=>compare((rows,raw)=>documentFor(rows,raw).status===404?rows[0]:documentFor(rows,raw)),/\/unknown/);}finally{rmSync(site,{recursive:true,force:true});}
});

import {compareFrame,comparisons} from './comparison.mjs';
test('route commands refuse unexpected, passing, reference and harness failures',async()=>{
  const mismatch=()=>compareFrame(1,2,'changed URL');
  const rows=[{name:'movement'}],waiting=[{check:'movement',reason:'changed URL'}];
  await comparisons(rows,mismatch,waiting);
  for(const [run,list] of [[mismatch,[]],[()=>1,waiting],[()=>{throw Error('reference unavailable')},waiting],[()=>{throw TypeError('missing door')},waiting]])
    await assert.rejects(()=>comparisons(rows,run,list));
});
