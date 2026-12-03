import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {copyFileSync,mkdtempSync,readdirSync,readFileSync,rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {basename,join,relative,resolve} from 'node:path';
import {tool} from '../../../../tools/browser/paths.mjs';

const root=resolve(import.meta.dir,'../../../..');
const build=['build','-p','exact-cli','--bin','exact'];
export const referenceFix='EXACT_CONTROL_WRITER_ABSENT=1 cargo '+build.join(' ');
// The reference publisher is this tree's publisher built without the admitted writer
// (`web/src/control/admission.rs`): it admits no document, and each entry of the admitted
// writer refuses to run. A run may name its binary in EXACT_CONTROL_REFERENCE. Otherwise
// it is built here and copied aside, and then the tree's own publisher is built again, so
// the build directory is left holding the publisher every other suite expects.
let reference;
export function referencePublisher(){
  if(reference)return reference;
  const named=process.env.EXACT_CONTROL_REFERENCE;
  if(named)return reference={publisher:named,close(){}};
  if(process.env.EXACT_TEST_TOOLS!==undefined)
    throw Error('The reference publisher is not declared; name the binary '+referenceFix+' builds in EXACT_CONTROL_REFERENCE');
  const built=spawnSync('cargo',[...build,'--message-format=json'],
    {cwd:root,encoding:'utf8',maxBuffer:64<<20,env:{...process.env,EXACT_CONTROL_WRITER_ABSENT:'1'}});
  if(built.error||built.status)throw Error('The reference publisher did not build: '+(built.error??built.stderr.slice(-2000))+'; run '+referenceFix);
  const executable=built.stdout.trim().split('\n').map(s=>JSON.parse(s)).findLast(a=>a.executable&&a.target.name==='exact').executable;
  const dir=mkdtempSync(join(tmpdir(),'web-reference-'));
  try{
    copyFileSync(executable,join(dir,basename(executable)));
    tool(root,'exact',build.slice(1));
  }catch(error){rmSync(dir,{recursive:true});throw error;}
  return reference={publisher:join(dir,basename(executable)),close(){rmSync(dir,{recursive:true,force:true});reference=undefined;}};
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
