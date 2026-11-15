import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { parseSync } from 'rolldown/utils';
import { root, out } from './compiler.mjs';
const web=resolve(root,'../../host/web-js');
export function declarations(file, roots, substitutions={}) {
  const source=readFileSync(file,'utf8'), parsed=parseSync(file,source);
  if(parsed.errors.length) throw Error(JSON.stringify(parsed.errors));
  const decls=new Map();
  for(const node of parsed.program.body) {
    const d=node.type==='ExportNamedDeclaration'?node.declaration:node;
    if(d?.type==='FunctionDeclaration'||d?.type==='ClassDeclaration') decls.set(d.id.name,{text:source.slice(d.start,d.end),node:d});
    if(d?.type==='VariableDeclaration') for(const v of d.declarations) if(v.id.type==='Identifier') decls.set(v.id.name,{text:`${d.kind} ${source.slice(v.start,v.end)};`,node:v});
  }
  const selected=new Set();
  function add(name) {
    if(selected.has(name)||name in substitutions)return;
    const d=decls.get(name);if(!d) return;selected.add(name);
    function visit(node) {
      if(!node||typeof node!=='object')return;
      if(node.type==='Identifier' && node.name!==name) add(node.name);
      for(const value of Object.values(node)) if(Array.isArray(value))value.forEach(visit);else if(value&&typeof value==='object')visit(value);
    }
    visit(d.node);
  }
  roots.forEach(add);
  return [...decls].filter(([name])=>selected.has(name)).map(([name,d])=>substitutions[name]??d.text).join('\n');
}
export function oracleSources() {
  mkdirSync(resolve(out,'oracle'),{recursive:true});
  const router=declarations(resolve(web,'router.js'),['routes','open_','push_','replace_','back_','select_','go_'],{say:''});
  const routeHead=`import {canonical,fragmentOf,enc,dec,matchPattern} from ${JSON.stringify(resolve(web,'route-pattern.js'))};\nconst say=()=>{}; class Refusal extends Error {}\n`;
  const functions=declarations(resolve(web,'roster.js'),['x_floor','x_length','x_first']);
  const fmt=declarations(resolve(web,'format.js'),['x_formatTime'],{other:''});
  const budget=declarations(resolve(web,'budget.js'),['x_range']);
  // The copied resource executes with synchronous values and an inert owner.
  // These substitutes are the excluded scheduler, overlay and inspection boundary.
  const resources=declarations(resolve(web,'resources.js'),['res'],{send:'',again:''});
  const resourceHead=`import {conforms,eq,equal,unchangedArguments,failureCode,failureReason,loneSurrogate,Refusal,Failed,checkArguments,finiteArguments} from ${JSON.stringify(resolve(web,'shape.js'))};
const sig = v => {const f=()=>f.n.v;f.n={v};return f;};
const memo=f=>Object.assign(f,{n:{}}), write=(n,v)=>n.v=v, W=(f,v)=>f.n.v=v, onEnd=()=>{}, keptAnswer=()=>null;
const READER=new Set(), checkpoint=()=>({}), Store={map:new Map()}, Restoring=false;
const Inspections={track(){},fail(){},placeholder(){},take(){},begin(){}}, Ov={shown:(_r,v)=>v,tick:()=>0};
const Origin={run:(_o,f)=>f(),now:()=>0}, Invocation={run:(_i,f)=>f(),id:0};
const Out=[], InspectionsUnused=null;
const data={uploads:{at:()=>null},answer:()=>{throw Error('install a synchronous answer');}};
const say=()=>{}, send=()=>{throw Error('asynchronous resource outside copied Lean model');};
`;
  const resSource=`${resourceHead}\n${resources}\nexport function resource(r,gate,args,force,answer) {
    Resources.length=0;
    data.answer=()=>({v:answer});
    const getArgs=Object.assign(()=>args,{gate:()=>gate});
    const m=res('r','source',getArgs,r[0],r[1]===null?undefined:r[1],'n',0,true);
    const row=Resources.at(-1);if(force)row.forced=true;
    const value=m();return [value,gate?row.settled??null:null,!gate];
  }\n`;
  const functionSource=`${functions}\n${fmt}\nclass Refusal extends Error {}\n${budget}\nexport const numeric=x_floor,text_len=x_length,collection=x=>{const v=x_first(x);return x.length?['some',v]:['none'];};\nexport const refusing=x=>{try{return x_range(x,[0],0);}catch(e){if(e.kind==='IterationLimit')return ['outside','list-bound'];if(e instanceof Trap)return ['error','range-count'];throw e;}};\nexport const formatting=(ms,off,two)=>x_formatTime(ms,off,two?'2-digit':'short','');\n`;
  const routerSource=`${routeHead}${router}\nroutes([['home','/',null,true,false],['detail','/d',0,false,false],['leaf','/d/l',1,false,false],['search','/s',null,true,false],['other','/s/o',3,false,false]]);\nexport function router(r,verb,location){return ({open:open_,push:push_,replace:replace_,back:back_,select:select_,go:go_})[verb](r,location);}\n`;
  const files={router:routerSource,functions:functionSource,resource:resSource};
  for(const [name,source]of Object.entries(files))writeFileSync(resolve(out,'oracle',name+'.js'),source);
  writeFileSync(resolve(out,'oracle','all.js'),Object.keys(files).map(n=>`export * from './${n}.js';`).join('\n'));
  // The small plan retains the actual root-preserving Back and floor.
  writeFileSync(resolve(out,'oracle','small.js'),routeHead+declarations(resolve(web,'router.js'),['back_'],{say:''})+'\nexport {back_ as do_back}; export const numeric=Math.floor;\n');
  return files;
}
if(import.meta.main){oracleSources();console.log('copied core adapters emitted');}
