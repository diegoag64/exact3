import { assertBunVersion } from '../../game/web/bun-pin.mjs';
assertBunVersion();
import assert from 'node:assert/strict';
import { readFile,writeFile } from 'node:fs/promises';
import { frameSchema } from '../ring/frame-schema.mjs';
const rows=frameSchema.record.record.find(([name])=>name==='commands')[1].vec.variants;
const helpers=[],known=new Map();
function read(t) {
  if(typeof t==='string')return `r.${t}()`;
  const key=JSON.stringify(t);if(known.has(key))return `${known.get(key)}(r)`;
  const name=`read${known.size}`;known.set(key,name);let body;
  if(t.record)body=`return {${t.record.map(([k,v])=>`${k}:${read(v)}`).join(',')}};`;
  else if(t.option)body=`return r.bool()?${read(t.option)}:null;`;
  else if(t.vec)body=t.vec==='u8'?'return r.blob(r.length());':`const n=r.length(),out=[];for(let i=0;i<n;i++)out.push(${read(t.vec)});return out;`;
  else if(t.array)body=`return [${Array.from({length:t.array[0]},()=>read(t.array[1])).join(',')}];`;
  else if(t.variants)body=`switch(r.u32()){${t.variants.map(([tag,n,fields])=>`case ${tag}:return {tag:${tag},name:'${n}'${fields.map(([k,v])=>`,${k}:${read(v)}`).join('')}};`).join('')}default:r.fail('unknown wire tag');}`;
  else throw Error('uncovered schema');
  helpers.push(`function ${name}(r){${body}}`);return `${name}(r)`;
}
// Only WebGPU actions live here. Fields, tags, offsets and enum choices come from Rust.
const actions={
  SetPipeline:"s.pass.setPipeline(@RenderPipeline:handle)",
  SetBindGroup:"s.pass.setBindGroup($index,@BindGroup:handle)",
  SetVertexBuffer:"s.pass.setVertexBuffer($slot,@Buffer:buffer,$offset,$size)",
  SetIndexBuffer:"s.pass.setIndexBuffer(@Buffer:buffer,$format,$offset,$size)",
  SetViewport:"s.pass.setViewport($viewport.x,$viewport.y,$viewport.width,$viewport.height,$viewport.min_depth,$viewport.max_depth)",
  SetScissor:"s.pass.setScissorRect($rect.x,$rect.y,$rect.width,$rect.height)",
  Draw:"s.pass.draw($vertices.end-$vertices.start,$instances.end-$instances.start,$vertices.start,$instances.start)",
  DrawIndexed:"s.pass.drawIndexed($indices.end-$indices.start,$instances.end-$instances.start,$indices.start,$base_vertex,$instances.start)",
  DrawIndirect:"s.pass.drawIndirect(@Buffer:buffer,$offset)",
  DrawIndexedIndirect:"s.pass.drawIndexedIndirect(@Buffer:buffer,$offset)",
};
const optional={CreateMipTexture:'mipCommands',WriteTextureMip:'mipCommands'};
const functions=rows.map(([tag,name,fields])=>{
  let body;
  if(actions[name]) {
    let offset=0;const fieldsByPath=new Map(),checks=[];
    const flatten=(t,path)=>{
      if(t.record){for(const [k,v] of t.record)flatten(v,`${path}.${k}`);return;}
      const p=`p+${offset}`,v=`v${fieldsByPath.size}`;let expr;
      if(t.variants){assert(t.variants.every(r=>!r[2].length));expr=`r.view.getUint32(${p},true)`;checks.push(`if(${t.variants.map(([n])=>`${v}!==${n}`).join('&&')})r.fail('unknown wire tag');`);offset+=4;}
      else if(t==='u64'){expr=`r.safe(r.view.getUint32(${p},true)+r.view.getUint32(p+${offset+4},true)*4294967296)`;offset+=8;}
      else {assert(['u32','i32'].includes(t));expr=`r.view.get${name==='SetViewport'?'Float32':t==='i32'?'Int32':'Uint32'}(${p},true)`;offset+=4;}
      fieldsByPath.set(path,{v,expr,t});
    };
    for(const [k,v] of fields)flatten(v,k);
    const refs=[];let action=actions[name].replace(/@(\w+):(\w+)/g,(_,kind,path)=>{
      const a=fieldsByPath.get(`${path}.index`),b=fieldsByPath.get(`${path}.generation`);assert(a&&b);
      const v=`h${refs.length}`;refs.push(`const ${v}=s.ref('${kind}',${a.v},${b.v});`);return `${v}.value`;
    });
    action=action.replace(/\$([\w.]+)/g,(_,path)=>{
      const f=fieldsByPath.get(path);assert(f,`unknown field ${name}.${path}`);
      if(f.t.variants)return `(${f.t.variants.map(([n,k])=>`${f.v}===${n}?'${k.toLowerCase()}':`).join('')}r.fail('unknown wire tag'))`;
      return f.v;
    });
    body=`const p=r.take(${offset});\n  const ${[...fieldsByPath.values()].map(f=>`${f.v}=${f.expr}`).join(',')};\n  ${checks.join('')}\n  if(!s.pass)r.fail('render pass absent');\n  ${refs.join('')}\n  if(s.run){if(s.defer)s.defer.push(()=>${action});else ${action};}`;
  } else {
    body=`if(s.run&&!s.direct)return s.command(s.frame.commands[s.index]);\n  const c={tag:${tag},name:'${name}'${fields.map(([k,v])=>`,${k}:${read(v)}`).join('')}};\n  s.frame.commands[s.index]=c;if(s.direct)s.command(c);else s.check(c);`;
  }
  return `function ${name}(r,s){\n  ${body}\n}`;
});
// The native conversion is the single mapping; browser absence refuses the capability.
const types=await readFile(new URL('./src/types.rs',import.meta.url),'utf8');
const conversion=await readFile(new URL('../wgpu/src/convert.rs',import.meta.url),'utf8');
const flags=Object.fromEntries([...types.match(/flags!\(TextureUsage \{([^}]+)\}/)[1].matchAll(/(\w+)=(\d+)/g)].map(([,name,value])=>[name,Number(value)]));
const usageRows=[...conversion.matchAll(/d::TextureUsage::(\w+),\s*wgpu::TextureUsages::(\w+)/g)].map(([,name,target])=>[flags[name],target]);
assert.equal(usageRows.length,Object.keys(flags).length,'every texture usage has one conversion');
const usage=`export function textureUsage(bits,api){let out=0;for(const [bit,name] of ${JSON.stringify(usageRows)})if(bits&bit){if(!api?.[name])throw Error('unsupported TransientAttachments; fix: use a device granting the capability or remove TRANSIENT');out|=api[name];}return out;}\n`;
const output=`// Generated from Rust wire declarations; run the frames generator.\n${usage}export const mipCommands=typeof EXACT_GPU_MIPS==='undefined'||EXACT_GPU_MIPS;\n${helpers.join('\n')}\n${functions.join('\n')}\nconst commandReaders=[];\n${rows.map(([tag,name])=>`${optional[name] ? `if(${optional[name]})` : ''}commandReaders[${tag}]=${name};`).join('\n')}\nObject.freeze(commandReaders);\nexport function readCommand(tag,r,s){const read=commandReaders[tag];if(!read)r.fail('unknown wire tag');return read(r,s); }\nexport const frameMagic=${JSON.stringify(frameSchema.magic)},frameVersion=${frameSchema.version};\n`;
const path=new URL('../ring/command-reader.mjs',import.meta.url);
if(process.argv.includes('--check')) {
  const current=await readFile(path,'utf8'),check=value=>assert.equal(value,output,'stale reader; fix: run the frames generator');check(current);
  assert.throws(()=>check(current.slice(1)),/stale reader/);console.log('generated reader current; stale seed refused');
} else await writeFile(path,output);
