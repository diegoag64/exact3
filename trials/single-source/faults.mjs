import { readFileSync,writeFileSync,mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { root,out,generate,readForm } from './compiler.mjs';
import { leanOut,toolchain } from './lean-build.mjs';
import { same,encode } from './wire.mjs';
const files={A:'table.json',B:'rules.rs',C:'rules.lean'};
function mutate(form,source) {
  if(form==='A') {
    const table=JSON.parse(source),f=table.functions.find(f=>f.name==='do_back');
    let changed;
    function visit(id) {
      const row=table.rows[id];
      if(row[0]==='call'&&row[1]==='lt'&&table.rows[row[2]]?.[0]==='num'&&table.rows[row[2]][1]===1)changed=row[2];
      for(const x of row.slice(row[0]==='call'||row[0]==='let'?2:1))if(Number.isInteger(x)&&x>=0&&x<id)visit(x);
    }
    visit(f.row);if(changed===undefined)throw Error('Back transition not found');
    table.rows[changed]=['num',0];
    const result='{"functions":[\n'+table.functions.map(f=>JSON.stringify(f)).join(',\n')+'\n],"rows":[\n'+table.rows.map(r=>JSON.stringify(r)).join(',\n')+'\n]}\n';
    return result;
  }
  const start=source.indexOf(form==='B'?'fn do_back':'def do_back'),end=source.indexOf(form==='B'?'fn do_select':'def do_select',start);
  const fragment=source.slice(start,end);
  const before=form==='B'?'lt(n(1.0), len(stack.clone()))':'lt (n (1)) (len stack)';
  const after=form==='B'?'lt(n(0.0), len(stack.clone()))':'lt (n (0)) (len stack)';
  if(!fragment.includes(before))throw Error('Back transition not found');
  return source.slice(0,start)+fragment.replace(before,after)+source.slice(end);
}
async function probe(cmd) {
  const p=Bun.spawn(cmd,{cwd:root,env:{...process.env,LEAN_PATH:leanOut},stdout:'pipe',stderr:'pipe'});
  const [stdout,stderr,status]=await Promise.all([new Response(p.stdout).text(),new Response(p.stderr).text(),p.exited]);
  return {status,diagnostic:(stdout+stderr).replaceAll(root,'trials/single-source')};
}
export async function faults() {
  const result={};const base=resolve(root,'target/faults');mkdirSync(base,{recursive:true});
  for(const form of ['A','B','C']) {
    const source=readFileSync(resolve(root,'sources',files[form]),'utf8'),mutant=mutate(form,source);
    const dir=resolve(base,form);mkdirSync(dir,{recursive:true});writeFileSync(resolve(dir,files[form]),mutant);
    generate(form,base,mutant);
    const line=source.split('\n').findIndex((l,i)=>l!==mutant.split('\n')[i])+1;
    const origin=`sources/${files[form]}:${line}`;
    const message=`SS-ROOT-BACK ${origin}: Back removed the root; restore the depth > 1 guard`;
    const expected=['home',[['home',[[0,'home','/','home',[],'']]]],1];
    const js=await import(resolve(dir,'small.js'));
    let javascript;
    try{if(!same(js.do_back(expected),expected))throw Error(message);javascript={status:0};}
    catch(e){javascript={status:1,diagnostic:e.message};}
    const rules=readFileSync(resolve(dir,'rules.rs'),'utf8');
    const driver=`#![allow(dead_code,unused_imports)]\n#[path=${JSON.stringify(resolve(root,'support/value.rs'))}]mod support;\nuse support::*;\n${rules}\nfn main(){let r=a(vec![s("home"),a(vec![a(vec![s("home"),a(vec![a(vec![n(0.0),s("home"),s("/"),s("home"),a(vec![]),s("")])])])]),n(1.0)]);assert_eq!(do_back(r.clone()),r,${JSON.stringify(message)});}\n`;
    writeFileSync(resolve(dir,'Fault.rs'),driver);
    const compiled=await probe(['rustc','--edition=2024',resolve(dir,'Fault.rs'),'-o',resolve(dir,'fault')]);
    if(compiled.status!==0)throw Error(`mutant did not compile: ${compiled.diagnostic}`);
    const rust=await probe([resolve(dir,'fault')]);
    const proof=readFileSync(resolve(dir,'Rules.lean'),'utf8')+'\n'+readFileSync(resolve(root,'support/proofs.lean.txt'),'utf8');
    writeFileSync(resolve(dir,'Fault.lean'),proof);
    const lean=await probe(['elan','run',toolchain,'lean','-DmaxHeartbeats=800000',resolve(dir,'Fault.lean')]);
    lean.diagnostic=message+'\n'+lean.diagnostic;
    if([rust,javascript,lean].some(r=>r.status===0))throw Error(`${form}: a target missed the changed transition`);
    result[form]={source:origin,input:encode(expected),rust,javascript,lean};
  }
  writeFileSync(resolve(root,'target/faults.json'),JSON.stringify(result,null,2)+'\n');console.log(JSON.stringify(result,null,2));return result;
}
if(import.meta.main)await faults();
