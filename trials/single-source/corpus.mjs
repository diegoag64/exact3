import { resolve } from 'node:path';
import { out } from './compiler.mjs';
import { decode, key, wireCase } from './wire.mjs';
export const seed='0x9e3779b97f4a7c15';
export async function batch(cmd,cases,options={}) {
  const input=cases.map(c=>JSON.stringify(wireCase(c))).join('\n')+'\n';
  const p=Bun.spawn(cmd,{stdin:new Blob([input]),stdout:'pipe',stderr:'pipe',...options});
  const [text,error,status]=await Promise.all([new Response(p.stdout).text(),new Response(p.stderr).text(),p.exited]);
  if(status!==0)throw Error(`${cmd.join(' ')}: exit ${status}\n${error}\n${text.slice(0,4000)}`);
  if(error.trim())throw Error(`${cmd[0]} emitted an unexpected diagnostic; fix the adapter or source:\n${error}`);
  const lines=text.trim().split('\n').filter(Boolean);
  if(lines.length!==cases.length)throw Error(`${cmd[0]} returned ${lines.length}/${cases.length} results; ${error}`);
  return lines.map(line=>decode(JSON.parse(line)));
}
export async function corpus(native) {
  const oracle=await import(resolve(out,'oracle/all.js'));
  const locations=['/','/d','/d#x','/s','/s/o','/absent','/d/l','/d/l#z','/d?q=x'];
  const resolved=await batch([native],locations.map(location=>({fn:'resolve',args:[location]})));
  const destination=new Map(locations.map((l,i)=>[l,resolved[i]]));
  const routerCase=(r,verb,location)=>{
    const [d,chain,roots]=destination.get(location)??[null,[],resolved[0][2]];
    return {fn:'router',args:[r,verb,verb==='select'?location:d,chain,roots],location};
  };
  const alphabet=[...['open','push','replace','go'].flatMap(verb=>locations.slice(0,6).map(location=>[verb,location])),['back',''],...['home','search','absent'].map(t=>['select',t])];
  const cases=[];
  let states=[['',[],0]];
  for(let depth=0;depth<2;depth++) {
    const next=new Map();
    const layer=[];
    for(const r of states)for(const [verb,location]of alphabet) layer.push({...routerCase(r,verb,location),domain:'router-exhaustive',depth});
    cases.push(...layer);
    for(const state of await batch([native],layer))next.set(key(state),state);
    states=[...next.values()];
  }
  const traces=[
    [['open','/d/l#z'],['push','/d'],['push','/d/l'],['go','/d'],['back','']],
    [['open','/d#x'],['push','/s/o'],['select','search'],['go','/d'],['go','/s/o']],
    [['open','/d?q=x'],['push','/d#x'],['replace','/d/l#z'],['go','/d'],['go','/d#x']],
  ];
  for(const trace of traces) {let r=['',[],0];for(const [verb,location]of trace){cases.push({...routerCase(r,verb,location),domain:'router-trace'});r=(await batch([native],[routerCase(r,verb,location)]))[0];}}
  // Exhaust every resource state over values 0/1, absent or 0/1 arguments,
  // both gate and refresh values, and both replies. Idle states carry no args.
  const resourceStates=[];
  for(const v of [0,1])for(const args of [null,[0],[1]])resourceStates.push([v,args,args===null]);
  for(const r of resourceStates)for(const gate of [false,true])for(const args of [[0],[1]])for(const force of [false,true])for(const answer of [0,1])
    cases.push({fn:'resource',args:[r,gate,args,force,answer],domain:'resource-exhaustive'});
  let state=BigInt(seed);
  const word=()=>{state^=state<<13n;state^=state>>7n;state^=state<<17n;state=BigInt.asUintN(64,state);return state;};
  const float=()=>{const v=new DataView(new ArrayBuffer(8));v.setBigUint64(0,word());return v.getFloat64(0);};
  const edge=[0,-0,NaN,Infinity,-Infinity,Number.MIN_VALUE,-Number.MIN_VALUE,Number.MAX_VALUE,-Number.MAX_VALUE,Number.MAX_SAFE_INTEGER,-Number.MAX_SAFE_INTEGER,-0.5,0.5,1.5,-1.5];
  for(const x of [...edge,...Array.from({length:256},float)])cases.push({fn:'numeric',args:[x],domain:'functions'});
  const scalars=['','a','😀','𝄞','é','\u0000','\uFFFF','\uFEFF','\u200d','漢'];
  for(const x of [...scalars,'a'.repeat(65536),...Array.from({length:128},()=>Array.from({length:Number(word()%20n)},()=>scalars[Number(word()%BigInt(scalars.length))]).join(''))])cases.push({fn:'text_len',args:[x],domain:'functions'});
  for(const x of [[],[0],[-0],[NaN],[Number.MAX_VALUE],['😀'],[[]],...Array.from({length:128},()=>Array.from({length:Number(word()%16n)},float))])cases.push({fn:'collection',args:[x],domain:'functions'});
  for(const x of [...edge,65536,65537,16,...Array.from({length:128},()=>Number(word()%33n)/2-2)])cases.push({fn:'refusing',args:[x],domain:'functions'});
  for(const ms of edge)for(const off of [...edge,-1080,1080,1081])for(const two of [false,true])cases.push({fn:'formatting',args:[ms,off,two],domain:'functions'});
  for(let i=0;i<256;i++)cases.push({fn:'formatting',args:[Number(word()%300000000000000n)-63000000000000,Number(word()%2161n)-1080,!!(word()&1n)],domain:'functions'});
  // The JavaScript copy lacks the mint limit. Keep the disagreement in the corpus.
  const r=oracle.router(['',[],0],'open','/');r[1]=r[1].slice(0,1);r[2]=9007199254740991;
  cases.push({...routerCase(r,'push','/d'),domain:'router-id-limit'});
  return cases.map((c,i)=>({...c,id:i,seed}));
}
