import { testAccess } from './tests/ring-test.mjs';
import { fixture, WebDevice } from './check/exact_gpu_web.js';
import { terminal } from './encoded.mjs';
export async function profile() {
  const d=await WebDevice.make(),encoded=typeof d.encode_fixture==='function';
  const setup=encoded?await d.encode_fixture(1,15,0):fixture(1,15,0);
  const frame=encoded?await d.encode_fixture(1,16,2000):fixture(1,16,2000);
  const submit=(id,f)=>encoded?d.submit_encoded(id,f):d.submit(id,f);
  submit(1n,setup);await terminal(d,1n);
  for(let i=0;i<50;i++){submit(2n,frame);await terminal(d,2n);}
  const floor=await webgpuFloor(d,()=>submit(2n,frame));
  const totals={},calls={},restores=[];let current='other',began=0,active=false;
  function wrap(o,name,bucket) {
    const f=o[name];o[name]=function(...args){
      if(!active)return f.apply(this,args);
      const at=performance.now(),parent=current;totals[parent]=(totals[parent]??0)+at-began;current=bucket;began=at;
      try{return f.apply(this,args);}finally{const end=performance.now();totals[bucket]=(totals[bucket]??0)+end-began;calls[bucket]=(calls[bucket]??0)+1;current=parent;began=end;}
    };restores.push(()=>o[name]=f);
  }
  for(const name of ['scan','preflight','execute','reference','reply'])wrap(testAccess(d),name,name==='reference'?'handles':name==='reply'?'replies':name);
  wrap(testAccess(d),'visit','fields and dispatch');
  for(const [p,names] of [[GPUDevice.prototype,['createCommandEncoder','pushErrorScope','popErrorScope']],[GPUCommandEncoder.prototype,['beginRenderPass','finish']],[GPURenderPassEncoder.prototype,['setPipeline','setBindGroup','setVertexBuffer','setIndexBuffer','draw','end']],[GPUQueue.prototype,['writeBuffer','submit']]])for(const name of names)wrap(p,name,'WebGPU');
  let elapsed=0;
  try {
    for(let i=0;i<200;i++) {
      active=true;current='other';began=performance.now();const start=began;submit(3n,frame);const end=performance.now();elapsed+=end-start;totals.other=(totals.other??0)+end-began;
      // Polling and waiting are outside synchronous submission, including callbacks.
      active=false;await terminal(d,3n);
    }
  } finally {restores.forEach(f=>f());d.free();}
  return {encoded,floor,submissions:200,elapsedMs:elapsed,exclusiveMs:totals,calls,method:'performance.now around nested executor stages and WebGPU calls; instrumented timing includes timer overhead'};
}

// Replay exactly the observed GPU calls, retaining resources and replacing transient results.
// This removes wire reads and handle lookup; its timer includes the small replay loop.
async function webgpuFloor(d,submit) {
  const statements=[],restores=[],constants=[],references=new Map(),pending=[];
  const value=x=>{
    if(references.has(x))return references.get(x);
    if(Array.isArray(x))return `[${x.map(value).join(',')}]`;
    if(x===undefined)return 'undefined';
    if(x===null||typeof x!=='object')return JSON.stringify(x);
    const name=`c[${constants.length}]`;constants.push(x);references.set(x,name);return name;
  };
  const plans=[[GPUDevice.prototype,['createCommandEncoder','pushErrorScope','popErrorScope']],[GPUCommandEncoder.prototype,['beginRenderPass','finish']],[GPURenderPassEncoder.prototype,['setPipeline','setBindGroup','setVertexBuffer','setIndexBuffer','draw','end']],[GPUQueue.prototype,['writeBuffer','submit']]];
  for(const [p,names] of plans)for(const name of names) {
    const f=p[name];p[name]=function(...args) {
      const call=`${value(this)}.${name}(${args.map(value).join(',')})`,result=f.apply(this,args);
      if(['createCommandEncoder','beginRenderPass','finish'].includes(name)) {
        const local=`v${statements.length}`;references.set(result,local);statements.push(`const ${local}=${call};`);
      } else statements.push(name==='popErrorScope'?`pending.push(${call});`:`${call};`);
      return result;
    };restores.push(()=>p[name]=f);
  }
  try{submit();}finally{restores.forEach(f=>f());}
  await terminal(d,2n);
  // Identical repeated calls become a loop, keeping the replay itself out of the call cost.
  const code=[];let groups=0;
  for(let i=0;i<statements.length;) {
    let count=1;
    while(i+2*count+1<statements.length&&statements[i]===statements[i+2*count]&&statements[i+1]===statements[i+2*count+1])count++;
    if(count>1){code.push(`for(let n=0;n<${count};n++){${statements[i]}${statements[i+1]}}`);i+=2*count;groups++;}
    else code.push(statements[i++]);
  }
  const replay=new Function('c','pending',code.join('\n')),samples=[];
  const counted=async run=>{
    let calls=0;const restore=[];
    for(const [p,names] of plans)for(const name of names){const f=p[name];p[name]=function(...args){calls++;return f.apply(this,args);};restore.push(()=>p[name]=f);}
    try{run(constants,pending);}finally{restore.forEach(f=>f());}
    await Promise.all(pending.splice(0));
    if(calls!==statements.length)throw Error(`WebGPU replay calls ${calls}; expected ${statements.length}`);
  };
  await counted(replay);
  let omissionSeed;
  try{await counted(new Function('c','pending',code.filter(line=>!line.startsWith('for(')).join('\n')));}
  catch(error){if(!/WebGPU replay calls/.test(error.message))throw error;omissionSeed=error.message;}
  if(!omissionSeed)throw Error('omitted GPU calls must fail the replay check');

  for(let i=0;i<250;i++) {
    const start=performance.now();replay(constants,pending);const elapsed=performance.now()-start;if(i>=50)samples.push(elapsed);
    const errors=await Promise.all(pending.splice(0));if(errors.some(Boolean))throw Error('WebGPU floor replay refused');
    await new Promise(requestAnimationFrame);
  }
  samples.sort((a,b)=>a-b);
  return {omissionSeed,calls:statements.length,repeatedGroups:groups,submissions:200,medianMs:(samples[99]+samples[100])/2,meanMs:samples.reduce((a,b)=>a+b,0)/200,method:'same WebGPU call sequence without wire reads or resource lookup; direct calls; repeated identical calls use a loop; 50 warmup frames; includes loop overhead'};
}
