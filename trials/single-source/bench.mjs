import { tool } from '../../tools/browser/paths.mjs';
import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { root,out } from './compiler.mjs';
import { run } from './lean-build.mjs';
import { batch } from './corpus.mjs';
import { spread } from './measure.mjs';
export async function bench() {
  await run(['cargo','build','-q','--release','--workspace']);
  const oracle=await import(resolve(out,'oracle/all.js'));
  const router=oracle.router(oracle.router(['',[],0],'open','/d/l'),'push','/s/o');
  const functions=[
    {fn:'numeric',args:[-1.25],iterations:50000},
    {fn:'text_len',args:['a😀é'.repeat(16)],iterations:10000},
    {fn:'collection',args:[Array.from({length:32},(_,i)=>i)],iterations:10000},
    {fn:'refusing',args:[32],iterations:1000},
    {fn:'formatting',args:[1730000000000,60,false],iterations:5000},
    {fn:'router',args:[router,'back',null,[],[]],location:'',iterations:5000},
    {fn:'resource',args:[[7,[0],false],true,[1],false,8],iterations:200},
  ];
  const result={scope:'pure record calls; copied Rust resource includes runner reconstruction, copied JavaScript resource includes memo and owner substitutes',rust:{},javascript:{}};
  for(const form of ['A','B','C','oracle']) {
    const command=form==='oracle'?[tool(root, 'single-source-oracle', ['--release','-p','single-source-oracle','--bin','single-source-oracle'])]:[tool(root, 'single-source-trial', ['--release','-p','single-source-trial','--bin','single-source-trial']),form];
    result.rust[form]=Object.fromEntries((await batch(command,functions)).map((v,i)=>[functions[i].fn,v]));
    const impl=form==='oracle'?oracle:await import(resolve(out,form,'all.js'));
    result.javascript[form]={};
    for(const c of functions) {
      let sink=0;
      const consume=v=>typeof v==='number'?(Number.isFinite(v)?v:1):typeof v==='string'?(v.length+(v.charCodeAt(0)||0)):Array.isArray(v)?v.length+consume(v[0]??0)+consume(v.at(-1)??0):0;
      const call=form==='oracle'&&c.fn==='router'?()=>impl.router(c.args[0],c.args[1],c.location):()=>impl[c.fn](...c.args);
      for(let i=0;i<1000;i++)sink+=consume(call());
      const samples=[];
      for(let sample=0;sample<7;sample++){const t=performance.now();for(let i=0;i<c.iterations;i++)sink+=consume(call());samples.push((performance.now()-t)*1e6/c.iterations);}
      // Retain a use of the result after every timed loop.
      if(!Number.isFinite(sink))throw Error('benchmark produced no finite checksum');
      result.javascript[form][c.fn]={...spread(samples),unit:'ns/op',iterations:c.iterations};
    }
  }
  writeFileSync(resolve(root,'target/bench.json'),JSON.stringify(result,null,2)+'\n');console.log(JSON.stringify(result,null,2));return result;
}
if(import.meta.main)await bench();
