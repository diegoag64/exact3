import { tool } from '../../tools/browser/paths.mjs';
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { root, out, generate } from './compiler.mjs';
import { buildLean, leanOut, toolchain, run } from './lean-build.mjs';
import { leanDrivers } from './lean-driver.mjs';
import { oracleSources } from './oracle-js.mjs';
import { corpus, batch, seed } from './corpus.mjs';
import { encode, same, wireCase } from './wire.mjs';
function complexity(x) {
  if(Array.isArray(x))return x.length+x.reduce((sum,v)=>sum+complexity(v),0);
  if(typeof x==='number')return x===0?0:Number.isFinite(x)?1+Math.log2(1+Math.abs(x)):2048;
  if(typeof x==='string')return x.length;
  return x===true?1:0;
}
export async function check() {
  const started=performance.now();
  for(const form of ['A','B','C'])generate(form);
  oracleSources();leanDrivers();
  await run(['cargo','build','-q','--workspace']);
  await buildLean();
  const native=tool(root, 'single-source-oracle', ['-p','single-source-oracle','--bin','single-source-oracle']);
  const cases=await corpus(native), baseline=await batch([native],cases);
  const jsOracle=await import(resolve(out,'oracle/all.js'));
  const js=cases.map(c=>{try{return c.fn==='router'?jsOracle.router(c.args[0],c.args[1],c.location):jsOracle[c.fn](...c.args);}catch(e){return ['adapter-or-executor-error',e.name,e.message];}});
  const counts={seed,cases:cases.length,domains:Object.fromEntries([...new Set(cases.map(c=>c.domain))].map(d=>[d,cases.filter(c=>c.domain===d).length])),forms:{},copied:{rust:0,javascript:0},findings:[],proofs:{}};
  let definition;
  for(const form of ['A','B','C']) {
    console.log(`checking ${form}: ${cases.length} inputs on Rust, Bun and Lean`);
    const rust=await batch([tool(root, 'single-source-trial', ['-p','single-source-trial','--bin','single-source-trial']),form],cases);
    const impl=await import(resolve(out,form,'all.js'));
    const generatedJS=cases.map(c=>impl[c.fn](...c.args));
    const lean=await batch(['elan','run',toolchain,'lean','-DmaxHeartbeats=800000','--run',resolve(out,form,'Main.lean')],cases,{cwd:root,env:{...process.env,LEAN_PATH:leanOut}});
    const expected=lean.map(x=>x[1]);
    if(definition && expected.some((v,i)=>!same(v,definition[i])))throw Error('oracle changed between forms; fix the harness');
    definition=expected;
    const targets={rust,javascript:generatedJS,lean:lean.map(x=>x[0])};
    counts.forms[form]={};
    for(const [target,values]of Object.entries(targets)) {
      const failures=cases.flatMap((c,i)=>same(values[i],expected[i])?[]:[{form,target,input:wireCase(c),actual:encode(values[i]),expected:encode(expected[i]),complexity:complexity(c.args)}]).sort((a,b)=>a.complexity-b.complexity);
      counts.forms[form][target]=failures.length;
      if(failures.length) {
        mkdirSync(resolve(root,'target/failures'),{recursive:true});
        writeFileSync(resolve(root,'target/failures',`${form}-${target}.json`),JSON.stringify(failures,null,2)+'\n');
        console.error(JSON.stringify(failures[0]));
      }
    }
    const proof=await run(['elan','run',toolchain,'lean','-DmaxHeartbeats=800000',resolve(out,form,'Proofs.lean')]);
    if(proof.includes('sorryAx') || proof.trim().split('\n').length!==3 || [...proof.matchAll(/axioms: \[(.*?)\]/g)].some(m=>m[1].split(', ').some(a=>!['propext','Classical.choice','Quot.sound'].includes(a))))throw Error(`unqualified proof ${form}: ${proof}`);
    counts.proofs[form]=proof.trim().split('\n');
  }
  for(const [target,values]of Object.entries({rust:baseline,javascript:js}))for(let i=0;i<cases.length;i++)if(!same(values[i],definition[i])) {
    counts.copied[target]++;
    const previous=counts.findings.find(f=>f.target===target&&f.fn===cases[i].fn&&f.input.domain===cases[i].domain);
    const witness={target,fn:cases[i].fn,count:(previous?.count??0)+1,input:wireCase(cases[i]),actual:encode(values[i]),expected:encode(definition[i]),complexity:complexity(cases[i].args)};
    if(previous){previous.count++;if(witness.complexity<previous.complexity)Object.assign(previous,witness);}else counts.findings.push(witness);
  }
  const outside=definition.map((v,i)=>Array.isArray(v)&&v[0]==='outside'?i:-1).filter(i=>i>=0);
  counts.outside={count:outside.length,caseIds:outside};
  counts.semanticCases=cases.length-outside.length;
  counts.wallMs=performance.now()-started;
  counts.reduction='smallest failing input within the fixed corpus by structural size and finite numeric magnitude; no global minimality claim';
  counts.uncovered=['asynchronous resource completions and cancellation: absent from copied Lean semantics','URL resolution: supplied as input to the six verbs','lone surrogates: outside Rust String and rejected by the copied JS shape boundary'];
  writeFileSync(resolve(root,'target/check.json'),JSON.stringify(counts,null,2)+'\n');
  console.log(JSON.stringify(counts,null,2));
  if(Object.values(counts.forms).some(row=>Object.values(row).some(n=>n!==0)))throw Error('candidate divergence; inspect target/failures and fix the source');
  return {counts,cases,expected:definition};
}
if(import.meta.main)await check();
