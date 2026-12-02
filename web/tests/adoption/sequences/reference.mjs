import {execFileSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {readdirSync,readFileSync} from 'node:fs';
import {join,relative} from 'node:path';

export const revision=readFileSync(new URL('./reference.commit',import.meta.url),'utf8').trim();
export const outsideRevision=readFileSync(new URL('./outside.commit',import.meta.url),'utf8').trim();
export function referencePublisher(tree,commit){
  if(!tree)throw Error('Supply the reference checkout with --reference-tree');
  const run=(cmd,args)=>execFileSync(cmd,args,{cwd:tree,encoding:'utf8',maxBuffer:32<<20});
  if(run('git',['rev-parse','HEAD']).trim()!==commit||run('git',['status','--porcelain','--untracked-files=no']).trim())
    throw Error('Capture needs the clean reference revision '+commit);
  const output=run('cargo',['build','--offline','-p','exact-cli','--bin','exact','--message-format=json']);
  return output.trim().split('\n').map(s=>JSON.parse(s)).findLast(a=>a.executable&&a.target.name==='exact').executable;
}
// The bytes of one published mode, without the receipt the harness writes beside them.
const hashes=new Map();
export function published(dir){
  if(hashes.has(dir))return hashes.get(dir);
  const hash=createHash('sha256');
  const walk=at=>{
    for(const entry of readdirSync(at,{withFileTypes:true}).sort((a,b)=>a.name<b.name?-1:1)){
      const path=join(at,entry.name);
      if(entry.isDirectory())walk(path);
      else if(entry.name!=='early-control.json')hash.update(relative(dir,path)+'\0').update(readFileSync(path));
    }
  };
  walk(dir);
  hashes.set(dir,hash.digest('hex'));
  return hashes.get(dir);
}
export function untouched({actions,deliveries,shown,model,globals,adoption,quietReads,writePhases}){
  return {actions,deliveries,shown,model,globals,adoption,reads:quietReads,writePhases};
}
