import { readFileSync, mkdirSync, existsSync, statSync } from 'node:fs';
import { resolve, dirname } from 'node:path';
import { root, out } from './compiler.mjs';
export const leanOut=resolve(root,'target/lean');
const sem=resolve(root,'../../semantics');
export const toolchain=readFileSync(resolve(sem,'lean-toolchain'),'utf8').trim();
export async function run(cmd, options={}) {
  const p=Bun.spawn(cmd,{cwd:root,env:{...process.env,LEAN_PATH:leanOut},stdout:'pipe',stderr:'pipe',...options});
  const [stdout,stderr,status]=await Promise.all([new Response(p.stdout).text(),new Response(p.stderr).text(),p.exited]);
  if(status!==0) throw Error(`${cmd.join(' ')} exited ${status}\n${stdout}\n${stderr}`);
  return stdout;
}
export async function buildLean() {
  mkdirSync(leanOut,{recursive:true});
  const seen=new Set();
  async function build(name,sourceRoot) {
    if(seen.has(name))return;seen.add(name);
    const path=resolve(sourceRoot,name.replaceAll('.','/')+'.lean');
    const text=readFileSync(path,'utf8');
    for(const match of text.matchAll(/^import (Contract\.[A-Za-z0-9.]+)/gm)) await build(match[1],sem);
    const output=resolve(leanOut,name.replaceAll('.','/')+'.olean');
    mkdirSync(dirname(output),{recursive:true});
    if(!existsSync(output)||statSync(output).mtimeMs<statSync(path).mtimeMs) {
      await run(['elan','run',toolchain,'lean','-DmaxHeartbeats=800000',`--root=${sourceRoot}`,'-o',output,path]);
    }
  }
  for(const name of ['Contract.Runtime','Contract.Eval','Contract.Route']) await build(name,sem);
  await build('Support',resolve(root,'support'));
  await build('Oracle',resolve(root,'support'));
  for(const form of ['A','B','C']) {
    await run(['elan','run',toolchain,'lean','-DmaxHeartbeats=800000',`--root=${resolve(out,form)}`,'-o',resolve(leanOut,`Rules${form}.olean`),resolve(out,form,'Rules.lean')]);
  }
}
if(import.meta.main) {await buildLean();console.log('Lean definitions checked for A, B and C');}
