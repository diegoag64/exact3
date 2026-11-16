import {readFileSync,writeFileSync} from 'node:fs';
import {join} from 'node:path';
import assert from 'node:assert/strict';
const dir=process.argv[2]??'trials/notes-compare/raw',read=n=>JSON.parse(readFileSync(join(dir,n+'.json'))),all=read('behaviour');
const select=side=>{const rows=all.filter(x=>x.side===side);return [...rows.find(x=>x.frames).frames,rows.find(x=>x.coldDetail).coldDetail]};
const left=select('exact2'),right=select('exact3'),visual=read('visual-review'),result=[];
for(let i=0;i<left.length;i++){
  const a=left[i],b=right[i];assert.equal(a.label,b.label);assert.ok(!a.error&&!b.error,a.error??b.error);
  const pixels=(r,side)=>visual.find(v=>v.side===side&&v.step===r.label).texts;
  const fields={visible:r=>r===a?pixels(r,'exact2'):pixels(r,'exact3'),renderedTextCandidates:r=>r.visible.map(n=>n.text),url:r=>r.url,history:r=>({added:r.history.entries.length-2,index:r.history.index-1,urls:r.history.entries.map(e=>e.url)}),requests:r=>r.sent,aborted:r=>r.aborted,title:r=>r.title,focus:r=>r.focus,scroll:r=>r.scroll,accessibility:r=>r.accessibility,tabs:r=>r.tabs,openPages:r=>r.openPages??[]};
  result.push({step:a.label,fields:Object.fromEntries(Object.entries(fields).map(([key,project])=>{const exact2=project(a),exact3=project(b);return [key,{equal:JSON.stringify(exact2)===JSON.stringify(exact3),exact2,exact3}]}))});
}
writeFileSync(join(dir,'differences.json'),JSON.stringify(result,null,2)+'\n');console.log(JSON.stringify({checkpoints:result.length,fieldsPerCheckpoint:Object.keys(result[0].fields).length,different:result.map(r=>({step:r.step,fields:Object.keys(r.fields).filter(k=>!r.fields[k].equal)}))}));
