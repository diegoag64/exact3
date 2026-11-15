import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { brotliCompressSync, constants } from 'node:zlib';
import { rolldown } from 'rolldown';
import { parseSync } from 'rolldown/utils';
import { root,out,entries,readForm,generate,reachable,printFunctions } from './compiler.mjs';
import { oracleSources } from './oracle-js.mjs';
import { run } from './lean-build.mjs';
export function spread(xs) {const sorted=xs.toSorted((a,b)=>a-b);return {min:sorted[0],median:sorted[Math.floor(sorted.length/2)],max:sorted.at(-1),samples:xs};}
export async function bundle(path,minify) {
  const b=await rolldown({input:path,logLevel:'silent'});
  try {const result=await b.generate({format:'esm',minify,comments:false,postBanner:'//# allFunctionsCalledOnLoad'});return result.output.filter(x=>x.type==='chunk').map(x=>x.code).join('\n');}finally{await b.close();}
}
export function mutableState(code) {
  const parsed=parseSync('delivered.js',code);if(parsed.errors.length)throw Error(JSON.stringify(parsed.errors));
  const bindings=new Map(),mutable=new Set();
  for(const raw of parsed.program.body) {
    const node=raw.type==='ExportNamedDeclaration'?raw.declaration:raw;
    if(node?.type==='VariableDeclaration')for(const d of node.declarations)if(d.id.type==='Identifier') {
      bindings.set(d.id.name,d);
      if(['ArrayExpression','ObjectExpression','NewExpression'].includes(d.init?.type))mutable.add(d.id.name);
    }
  }
  function rootName(node){if(node?.type==='Identifier')return node.name;if(node?.type==='MemberExpression')return rootName(node.object);return null;}
  function visit(node){if(!node||typeof node!=='object')return;
    if(node.type==='AssignmentExpression'||node.type==='UpdateExpression') {const name=rootName(node.left??node.argument);if(bindings.has(name))mutable.add(name);}
    for(const value of Object.values(node)){if(Array.isArray(value))value.forEach(visit);else if(value&&typeof value==='object')visit(value);}
  }
  visit(parsed.program);return [...mutable].sort();
}
function sourceStats(fs,path) {
  let nodes=0;function walk(e){nodes++;if(e.let){walk(e.value);walk(e.body);}if(e.if){walk(e.if);walk(e.yes);walk(e.no);}(e.args??e.arr??[]).forEach(walk);}
  fs.forEach(f=>walk(f.body));const text=readFileSync(resolve(root,path),'utf8');
  return {lines:text.trimEnd().split('\n').length,bytes:Buffer.byteLength(text),expressionNodes:nodes,maxLine:Math.max(...text.split('\n').map(x=>x.length))};
}
export async function measure() {
  oracleSources();const report={tools:{bun:Bun.version,rust:(await run(['rustc','--version'])).trim(),rolldown:'1.2.9',brotli:{quality:11,sizeHint:true}},bytes:{},state:{},generation:{},compile:{},source:{},generator:{}};
  for(const form of ['A','B','C']) {
    const fs=readForm(form);generate(form);
    report.source[form]=sourceStats(fs,`sources/${{A:'table.json',B:'rules.rs',C:'rules.lean'}[form]}`);
    const times=[];generate(form);
    for(let i=0;i<7;i++){const t=performance.now();generate(form);times.push(performance.now()-t);}
    report.generation[form]=spread(times);
  }
  for(const form of ['A','B','C']) {
    const fs=readForm(form), sourcePath=`sources/${{A:'table.json',B:'rules.rs',C:'rules.lean'}[form]}`;
    const text=readFileSync(resolve(root,sourcePath),'utf8'), lines=text.trimEnd().split('\n').length;
    report.source[form].pieces={};report.generation[form].pieces={};
    for(const [piece,roots]of Object.entries(entries)) {
      const selected=reachable(fs,roots);let nodes=0;
      function walk(e){nodes++;if(e.let){walk(e.value);walk(e.body);}if(e.if){walk(e.if);walk(e.yes);walk(e.no);}(e.args??e.arr??[]).forEach(walk);}
      selected.forEach(f=>walk(f.body));
      const sourceLines=form==='A'?nodes+selected.length:selected.reduce((sum,f)=>{const i=fs.indexOf(f);return sum+(fs[i+1]?.line??lines+1)-f.line;},0);
      report.source[form].pieces[piece]={lines:sourceLines,expressionNodes:nodes,functions:selected.length};
      const times=[];
      for(let i=0;i<7;i++){const start=performance.now();const rules=reachable(readForm(form),roots);for(const target of ['rs','js','lean'])printFunctions(rules,target);times.push(performance.now()-start);}
      report.generation[form].pieces[piece]=spread(times);
    }
  }
  const fixed=['compiler.mjs','support/value.js','support/value.rs','support/Support.lean'];
  for(const file of fixed)report.generator[file]=readFileSync(resolve(root,file),'utf8').trimEnd().split('\n').length;
  for(const form of ['A','B','C','oracle']) {
    report.bytes[form]={};report.state[form]={};
    for(const piece of Object.keys(entries)) {
      const path=resolve(out,form,piece+'.js');
      const raw=await bundle(path,false),min=await bundle(path,true);
      const bytes=Buffer.from(min);
      report.bytes[form][piece]={raw:Buffer.byteLength(raw),min:bytes.length,brotli:brotliCompressSync(bytes,{params:{[constants.BROTLI_PARAM_QUALITY]:11,[constants.BROTLI_PARAM_SIZE_HINT]:bytes.length}}).length};
      report.state[form][piece]=mutableState(raw);
      mkdirSync(resolve(out,form,'delivered'),{recursive:true});writeFileSync(resolve(out,form,'delivered',piece+'.js'),min);
    }
  }
  const compileDir=resolve(root,'target/compile');mkdirSync(compileDir,{recursive:true});
  const support=readFileSync(resolve(root,'support/value.rs'),'utf8');
  const preamble=`#![allow(dead_code,private_interfaces,unused_imports)]\nmod support {\n${support.replace('#![allow(dead_code)]','')}\n}\nuse support::*;\n`;
  async function compile(label,source){const file=resolve(compileDir,label+'.rs');writeFileSync(file,source);const samples=[];
    for(let i=0;i<3;i++){const t=performance.now();await run(['rustc','--crate-name','trial','--edition=2024','--crate-type','rlib','-O',file,'-o',resolve(compileDir,label+'.rlib')]);samples.push(performance.now()-t);}return spread(samples);}
  report.compile.baseline=await compile('substrate',preamble+'pub fn identity(x:V)->V{x}\n');
  for(const form of ['A','B','C']) {report.compile[form]={};const fs=readForm(form);
    for(const [piece,roots]of Object.entries(entries)) {
      const selected=reachable(fs,roots);
      const original=readFileSync(resolve(root,'sources/rules.rs'),'utf8').split('\n');
      const source=(form==='B'?selected.map(f=>{const i=fs.indexOf(f);return original.slice(f.line-1,(fs[i+1]?.line??original.length+1)-1).join('\n');}).join('\n'):printFunctions(selected,'rs')).replace(/^fn (\w+)/gm,(line,name)=>roots.includes(name)?'pub '+line:line);
      report.compile[form][piece]=await compile(`${form}_${piece}`,preamble+source);
    }
  }
  writeFileSync(resolve(root,'target/measure.json'),JSON.stringify(report,null,2)+'\n');console.log(JSON.stringify(report,null,2));return report;
}
if(import.meta.main)await measure();
