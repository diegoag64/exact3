import {fixtureDeadlineMs} from './support/browser.mjs';

// The server owns readiness; clients await its record, rather than elapsed time.
export class Recorder {
  listeners=new Set();pending=[];
  record(run,slow=false){if(slow){this.pending.push(run);if(this.listeners.size)this.flush();}else run();}
  flush(){for(const run of this.pending.splice(0))queueMicrotask(run);}
  changed(){for(const f of [...this.listeners])f();}
  wait(predicate,label) {
    return new Promise((resolve,reject)=>{
      const finish=error=>{clearTimeout(timer);this.listeners.delete(check);error?reject(error):resolve();};
      const check=()=>{if(predicate())finish();};
      const timer=setTimeout(()=>finish(Error(`${label}: server record deadline ${fixtureDeadlineMs} ms`)),fixtureDeadlineMs);
      this.listeners.add(check);this.flush();check();
    });
  }
}
