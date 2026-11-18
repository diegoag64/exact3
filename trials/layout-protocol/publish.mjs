import { tool } from '../../tools/browser/paths.mjs';
// Contributor-side fixture assembly; an author's toolchain does not run this file.
import {readFileSync,writeFileSync,mkdirSync,cpSync,existsSync} from 'node:fs';
import {resolve,join} from 'node:path';
import {spawnSync} from 'node:child_process';
const here=import.meta.dir,repo=resolve(here,'../..');
export function replaceOnce(source,from,to){
  const count=source.split(from).length-1;
  if(count!==1)throw Error(`content anchor occurs ${count} times; expected exactly one`);
  return source.replace(from,to);
}
export function publish(task,arm,content,out,{broken=false}={}){
  if(existsSync(out))throw Error('fixture output already exists');
  mkdirSync(out,{recursive:true});const app=join(out,'app');mkdirSync(app);
  let source=readFileSync(join(here,'tasks',task.id,(broken?task.broken:task.references)[arm]),'utf8');
  // Content is authored data; no source text hook may silently disappear.
  if(content==='held_out'){
    for(const [key,value] of Object.entries(task.content.held_out)){
      source=replaceOnce(source,`derive ${key} = ${JSON.stringify(task.content.shown[key])}`,`derive ${key} = ${JSON.stringify(value)}`);
    }
  }
  const references=join(here,'tasks',task.id,'references');
  for(const path of ['assets','app.forma'])if(existsSync(join(references,path)))cpSync(join(references,path),join(app,path),{recursive:true});
  writeFileSync(join(app,'app.contract'),source);
  writeFileSync(join(app,'app.json'),JSON.stringify({name:'Screen',app:{id:'dev.exact.layout.screen',name:'Screen'},layoutDefaults:arm}));
  const built=spawnSync(tool(here,'layout-protocol',['--locked','--bin','layout-protocol']),['build',app,join(out,'site')],{cwd:repo,encoding:'utf8',maxBuffer:1<<22});
  if(built.status!==0)throw Error(`publication refused: ${built.stdout}\n${built.stderr}`);
  return join(out,'site');
}
