import { assertBunVersion } from '../../../game/web/bun-pin.mjs';
assertBunVersion();
import { execFileSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
const text=new TextDecoder();
function reader(bytes) {
  return {bytes,at:0,take(n){if(!Number.isSafeInteger(n)||n<0||n>bytes.length-this.at)throw Error('truncated section length');const p=this.at;this.at+=n;return bytes.subarray(p,this.at);},
    u(){let n=0,shift=0,b;do{b=this.take(1)[0];n+=(b&127)*2**shift;shift+=7;if(shift>49)throw Error('length overflow');}while(b&128);return n;},
    str(){return text.decode(this.take(this.u()));}};
}
function category(name) {
  if(/exact_gpu_device.*(validate|validation|ResourceTable|ResourceChanges)/.test(name))return 'validator';
  if(/^(<?dlmalloc::|<?alloc::alloc::|__rustc::__(rdl|rust)_(alloc|dealloc|realloc))/.test(name))return 'allocator';
  if(/(core.*(fmt|panick|panic)|std.*(panic|backtrace)|rust_begin_unwind|rust_panic|__rg_oom)/.test(name))return 'formatting and panic';
  if(/exact_gpu_(ring_fixture|web_fixture)/.test(name)||/^(fixture|fixture_surface|session_|input|output|prepare|finish|surface)/.test(name))return 'frame builder';
  if(/exact_gpu_device/.test(name))return 'encoder and types';
  return 'other support';
}
export function inspectWasm(bytes) {
  const r=reader(bytes),sections={},names=new Map(),bodies=[],data=[];let imports=0,codeFraming=0;
  if(String([...r.take(8)])!=='0,97,115,109,1,0,0,0')throw Error('wasm header');
  while(r.at<bytes.length){const begin=r.at,id=r.take(1)[0],size=r.u(),s=reader(r.take(size));let label=String(id);
    if(id===0){label=`custom:${s.str()}`;if(label==='custom:name')while(s.at<s.bytes.length){const sub=s.take(1)[0],n=s.u(),v=reader(s.take(n));if(sub===1){const count=v.u();for(let i=0;i<count;i++)names.set(v.u(),v.str());}}}
    if(id===2){const n=s.u();for(let i=0;i<n;i++){s.str();s.str();const kind=s.take(1)[0];if(kind!==0)throw Error('accounting expects plain function imports');s.u();imports++;}}
    if(id===10){const n=s.u();for(let i=0;i<n;i++){const n=s.u();bodies.push(n);s.take(n);}codeFraming=size-bodies.reduce((a,b)=>a+b,0);}
    if(id===11){const n=s.u();for(let i=0;i<n;i++){const mode=s.u();if(mode===2)s.u();if(mode!==1){if(s.take(1)[0]!==65)throw Error('data offset must be i32.const');s.u();if(s.take(1)[0]!==11)throw Error('data offset terminator');}data.push(s.take(s.u()));}}
    sections[label]=(sections[label]??0)+r.at-begin;
  }
  const result={total:bytes.length,sections,codeBodies:bodies.reduce((a,b)=>a+b,0),codeFraming,bodies:{},modules:{},functions:[]};
  bodies.forEach((size,i)=>{const name=names.get(i+imports)??`unnamed:${i+imports}`,kind=category(name);result.bodies[kind]=(result.bodies[kind]??0)+size;
    const demangled=name.replace(/^_ZN\d+/,'').replace(/\d+/g,'::'),module=(demangled.split('::').slice(0,2).join('::')||name);
    result.modules[module]=(result.modules[module]??0)+size;result.functions.push({name,bytes:size,category:kind});});
  result.dataBytes=data.reduce((n,b)=>n+b.length,0);
  // WGSL is static data, not a function body. The source literals identify its exact spans.
  result.shaderBytes=0;
  return result;
}
export async function account(path) {
  const bytes=await readFile(path),result=inspectWasm(bytes),sources=await Promise.all(['gpu/ring/fixture/src/lib.rs','gpu/web/fixture/src/lib.rs'].map(p=>readFile(p,'utf8')));
  const shaders=new Set(sources.flatMap(s=>[...s.matchAll(/br#"([\s\S]*?)"#/g)].map(m=>m[1])));
  for(const shader of shaders){const b=Buffer.from(shader);let at=bytes.indexOf(b);if(at<0)throw Error('shader text missing from named fixture');while(at>=0){result.shaderBytes+=b.length;at=bytes.indexOf(b,at+b.length);}}
  result.otherDataBytes=result.dataBytes-result.shaderBytes;
  if(result.functions.some(f=>f.name.startsWith('unnamed:')))throw Error('names missing; fix: build with CARGO_PROFILE_RELEASE_STRIP=debuginfo');
  const demangled=execFileSync('c++filt',{input:result.functions.map(f=>f.name).join('\n')+'\n',encoding:'utf8'}).trim().split('\n');
  if(demangled.length!==result.functions.length)throw Error('name count differs after demangling');
  result.bodies={};result.modules={};
  result.functions.forEach((f,i)=>{f.name=demangled[i];f.category=category(f.name);f.module=f.name.match(/(?:exact_gpu_\w+|core|alloc|std|dlmalloc)(?:::\w+){0,2}/)?.[0]??'exports';result.bodies[f.category]=(result.bodies[f.category]??0)+f.bytes;result.modules[f.module]=(result.modules[f.module]??0)+f.bytes;});
  return result;
}
if(import.meta.main){const result=await account(process.argv[2]),functions=result.functions;delete result.functions;console.log(JSON.stringify(result,null,2).slice(0,-2)+',\n  \"functions\": [\n'+functions.map(f=>'    '+JSON.stringify(f)).join(',\n')+'\n  ]\n}');}
