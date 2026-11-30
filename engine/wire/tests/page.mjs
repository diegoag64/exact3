import {pathToFileURL} from 'node:url';
const w=await import(pathToFileURL(process.argv[2]));
let text=''; for await(const chunk of process.stdin) text+=chunk;
const input=JSON.parse(text), work=()=>({lookups:0,payload_read:0,payload_written:0});
const result=[];
for(const row of input) {
  const counts=work(),started=performance.now();
  if(row.repairs) {result.push({repairs:w.repairs});continue;}
  try {
    if(row.deliveryVerdict) {
      const delivery=w.read(Uint8Array.from(row.deliveryVerdict),counts);
      result.push(Object.keys(w.Verdict).find(name=>w.Verdict[name]===delivery.verdict));
      continue;
    }
    if(row.survivorStorage) {
      const state=new w.Reference(7n,counts),g=state.start(),other=row.other?state.start():g;
      const survivor=state.issue(other,'survivor',3n,0n),calls=[];
      const frame={envelope:{version:w.VERSION,session:7n,generation:g,correlation:0n},kind:2,failure:0,detail:'',payload:new Uint8Array()};
      let bounded=true;counts.lookups=0;for(let i=0;i<row.n;i++)calls.push(state.issue(g,'burst',3n,0n));
      for(const a of calls){frame.envelope.correlation=a;const got=state.receive(g,3n,w.write(frame,counts),()=>true,counts);if(got.decision.verdict!==w.Verdict.Accepted)throw Error('burst refused');if(state.retainedSlots()>4*(state.remembered()-2))bounded=false;}
      const burst=counts.lookups;counts.lookups=0;const ended=state.retire(g,w.Failure.Trap);
      const out={bounded,burst,retire:counts.lookups,remaining:state.entries.size,ended:ended.length,slots:state.retainedSlots(),elapsed_ms:performance.now()-started};
      if(row.other&&state.retire(other,w.Failure.Trap)[0].correlation!==survivor)throw Error('survivor lost');
      result.push(out);continue;
    }
    if(row.lifecycleCase?.operation==='checker')row.reentrant=row.lifecycleCase.action;
    if(row.lifecycleCase&&row.lifecycleCase.operation!=='checker') {
      const c=row.lifecycleCase,state=new w.Reference(7n),g=state.start();let checks=0,ended=[],a,restarted;
      const frame={envelope:{version:w.VERSION,session:7n,generation:g,correlation:0n},kind:2,failure:0,detail:'',payload:new Uint8Array()};
      const deliver=()=>state.receive(g,3n,w.write(frame,counts),()=>{checks++;if(c.operation==='throw')throw Error('checker failed');return true;},counts);
      if(c.operation==='zero') {if(c.issued)state.issue(g,'a',3n,0n);}
      else {
        a=state.issue(g,'a',3n,0n);frame.envelope.correlation=a;
        if(c.operation!=='restart')state.issue(g,'b',3n,0n);
      }
      if(c.operation==='retire') {state.setOwner(a,w.Owner[c.owner]);state.setSuspended(c.suspended);frame.kind=c.event==='Control'?5:2;frame.failure=w.Failure[c.failure];if(frame.kind===5)frame.envelope.correlation=0n;}
      if(c.operation==='suspend')state.setSuspended(true);
      if(c.operation==='cancel') {state.setOwner(a,w.Owner[c.owner]);state.setOwner(a,w.Owner.Active);}
      if(c.operation==='duplicate')deliver();
      if(c.operation==='restart') {ended=state.retire(g,w.Failure.Retired);const next=state.start(),b=state.issue(next,'next',3n,0n);restarted=next>g&&b>a;}
      const got=deliver();ended.push(...got.ended);
      const out={verdict:got.decision.verdict,spend:got.decision.spend,remaining:state.entries.size,checks,ended:ended.length,named:ended.map(e=>e.source).sort()};
      if(c.operation==='suspend') {state.setSuspended(false);out.resumed=deliver().decision.verdict;}
      if(c.operation==='throw')out.redelivery=deliver().decision.verdict;
      if(c.operation==='restart')out.monotonic=restarted;
      result.push(out);continue;
    }
    if(row.reentrant) {
      const state=new w.Reference(7n),g=state.start(),a=state.issue(g,'a',3n,0n);
      const frame={envelope:{version:w.VERSION,session:7n,generation:g,correlation:a},kind:2,failure:0,detail:'',payload:new Uint8Array()};
      const bytes=w.write(frame,counts);let checks=0,nested,ended=[];
      const got=state.receive(g,3n,bytes,()=>{
        checks++;
        if(row.reentrant==='retire')ended=state.retire(g,w.Failure.Trap);
        if(row.reentrant==='cancel')state.setOwner(a,w.Owner.Inactive);
        if(row.reentrant==='duplicate')nested=state.receive(g,3n,bytes,()=>{checks++;return true;},counts).decision;
        return true;
      },counts);
      result.push({verdict:got.decision.verdict,spend:got.decision.spend,checks,nested:nested?.verdict,ended:ended.length,named:ended.map(e=>e.source).sort(),remaining:state.entries.size});continue;
    }
    if(row.cancellation) {
      const state=new w.Reference(7n),generation=state.start(),frame=w.read(Uint8Array.from(row.bytes),counts);
      frame.envelope.generation=generation;let checks=0,last,retained=0,revivals=0;
      for(let n=0;n<row.cancellation;n++) {
        frame.envelope.correlation=state.issue(generation,'query',3n,0n);
        if(!state.setOwner(frame.envelope.correlation,w.Owner.Inactive))throw Error('call not cancelled');
        if(state.entries.size!==0)retained++;if(state.setOwner(frame.envelope.correlation,w.Owner.Active))revivals++;
        last=state.receive(generation,3n,w.write(frame,counts),()=>{checks++;return true;},counts).decision;
      }
      result.push({remembered:state.remembered(),checks,last:last.verdict,retained,revivals});continue;
    }
    if(row.oneShot) {
      const state=new w.Reference(7n),generation=state.start(),correlation=state.issue(generation,'query',3n,0n);
      const frame=w.read(Uint8Array.from(row.bytes),counts);frame.envelope.generation=generation;frame.envelope.correlation=correlation;
      const bytes=w.write(frame,counts);let applications=0,checks=0;const decisions=[];
      for(let i=0;i<2;i++){const got=state.receive(generation,3n,bytes,()=>{checks++;return true;},counts);if(got.decision.verdict===w.Verdict.Accepted)applications++;decisions.push(got.decision.verdict);}
      result.push({applications,checks,decisions});continue;
    }
    if(row.lifecycleLaw) {
      const state=new w.Reference(7n,counts);const generation=state.start(),startKeys=counts.lookups;
      const frame=w.read(Uint8Array.from(row.bytes),counts);frame.envelope.generation=generation;
      for(let i=0;i<row.past;i++) {frame.envelope.correlation=state.issue(generation,'query',3n,0n);state.receive(generation,3n,w.write(frame,counts),()=>true,counts);}
      let first,issueKeys;
      for(let i=0;i<row.n;i++) {counts.lookups=0;const key=state.issue(generation,'query',3n,0n);if(i===0)first=key;issueKeys=counts.lookups;if(issueKeys!==3)throw Error('issue bound');}
      frame.envelope.correlation=first;const bytes=w.write(frame,counts);counts.lookups=0;
      const got=state.receive(generation,3n,bytes,()=>true,counts),replyKeys=counts.lookups;
      if(got.decision.verdict!==w.Verdict.Accepted)throw Error('reply refused');
      const cancelled=state.issue(generation,'cancelled',3n,0n);counts.lookups=0;
      if(!state.setOwner(cancelled,w.Owner.Inactive))throw Error('owner cancellation refused');const cancelKeys=counts.lookups;
      counts.lookups=0;const ended=state.retire(generation,w.Failure.Trap);
      if(ended.length!==row.n-1||state.entries.size!==0)throw Error('retirement incomplete');
      result.push({n:row.n,past:row.past,start_keys:startKeys,issue_keys:issueKeys,reply_keys:replyKeys,cancel_keys:cancelKeys,retire_keys:counts.lookups,retire_bound:1+16+80*row.n,elapsed_ms:performance.now()-started});continue;
    }
    if(row.history) {
      const state=new w.Reference(7n),generation=state.start();
      const frame=w.read(Uint8Array.from(row.bytes),counts);frame.envelope.generation=generation;
      for(let n=0;n<row.history;n++) {
        frame.envelope.correlation=state.issue(generation,'query',3n,0n);
        const got=state.receive(generation,3n,w.write(frame,counts),()=>true,counts);
        if(got.decision.verdict!==w.Verdict.Accepted) throw Error('call not admitted');
      }
      const ended=state.receive(generation,3n,w.write(frame,counts),()=>true,counts).decision;
      const old=frame.envelope.correlation;state.retire(generation,w.Failure.Retired);
      const next=state.start(),correlation=state.issue(next,'next',3n,0n);
      const late=state.receive(next,3n,w.write(frame,counts),()=>true,counts).decision;
      result.push({ended,late,monotonic:next>generation&&correlation>old,remembered:state.remembered()});continue;
    }
    if(row.retirement) {
      const state=new w.Reference(7n),old=state.start(),next=state.start();
      for(let n=0;n<3;n++) state.issue(old,`source${n}`,3n,0n);
      const nextCall=state.issue(next,'next',3n,0n);
      const control=w.read(Uint8Array.from(row.bytes),counts);control.envelope.generation=old;
      const got=state.receive(old,3n,w.write(control,counts),()=>true,counts);
      const reply={envelope:{version:w.VERSION,session:7n,generation:old,correlation:1n},kind:2,failure:0,detail:'',payload:new Uint8Array()};
      const late=state.receive(old,3n,w.write(reply,counts),()=>true,counts).decision;
      reply.envelope.generation=next;reply.envelope.correlation=nextCall;
      const unaffected=state.receive(next,3n,w.write(reply,counts),()=>true,counts).decision;
      result.push({ended:got.ended.map(e=>({source:e.source,failure:e.failure})),late,unaffected,remaining:state.entries.size});continue;
    }

    if(row.context) {
      const c={...row.context,session:BigInt(row.context.session),generation:BigInt(row.context.generation),carrier_generation:BigInt(row.context.carrier_generation),retired_generation:BigInt(row.context.retired_generation??0),highest_correlation:BigInt(row.context.highest_correlation??0)};
      const table=new w.Entries(row.entries.map(([k,e])=>[BigInt(k),{...e,session:BigInt(e.session),generation:BigInt(e.generation),carrier_generation:BigInt(e.carrier_generation),signature:BigInt(e.signature??0)}]),counts);
      for(const owner of row.transitions??[]) w.setOwner(table.get(11n),owner);
      if(row.direct) {const frame=w.read(Uint8Array.from(row.bytes),counts);result.push({decision:w.matching(table,c,frame,row.typed,counts),counts});continue;}
      let checks=0;
      const got=w.receive(table,c,Uint8Array.from(row.bytes),(frame,entry)=>{checks++;if(row.throwChecker) throw Error('invalid value');if(row.signatures) return entry?.session===7n&&String(frame.payload)===String(row.signatures[entry.signature.toString()]);return row.typed;},counts);
      if(row.direct&&got.frame) got.decision=w.matching(table,c,got.frame,row.typed,counts);
      got.decision.checks=checks;
      if(!got.frame) {result.push({decision:got.decision,rejected:true,counts});continue;}
      const bytes=[...w.write(got.frame,counts)];
      result.push({bytes,decision:got.decision,counts,elapsed_ms:performance.now()-started});
    } else {
      const m=w.read(Uint8Array.from(row.bytes),counts);
      if(row.readOnly){result.push({decoded:m.kind});continue;}
    if(row.limits) {
      m.payload=new Uint8Array(w.MAX_PAYLOAD);
      const full=w.write(m,counts),back=w.read(full,counts);
      if(back.payload.length!==w.MAX_PAYLOAD) throw Error('largest payload refused');
      m.payload=new Uint8Array(w.MAX_PAYLOAD+1);
      let refused;try{w.write(m,counts);}catch(e){refused=e;}
      if(refused!==w.Failure.PayloadTooLarge) throw Error('payload growth escaped');
      result.push({largest:back.payload.length,refused});continue;
    }

      const bytes=[...w.write(m,counts)];
      // The real platform transfer API, independent of the byte comparison.
      const channel=new MessageChannel(); let received=0;
      const got=new Promise(resolve=>{channel.port2.onmessage=e=>{received++;resolve(new Uint8Array(e.data));};});
      const sent=w.post(channel.port1,m,work());
      if(sent.byteLength!==0) throw Error('sender view retained after transfer');
      const arrival=await got;
      if(received!==1||String(arrival)!==String(bytes)) throw Error('transfer changed the message');
      channel.port1.close();channel.port2.close();
      result.push({bytes,counts,elapsed_ms:performance.now()-started});
    }
  } catch(error) { if(typeof error!=='number') throw error;result.push({error}); }
}
process.stdout.write(JSON.stringify(result));
