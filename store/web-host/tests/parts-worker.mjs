import '../worker.mjs';
// The shipped worker with a clock around each maintenance call of the module and around
// each file call inside one (`call-parts.mjs`). A message `{parts: true}` is answered with
// the calls since the last asking.
const log = [];
let current, last, debt = 0;
const real = WebAssembly.instantiateStreaming;
WebAssembly.instantiateStreaming = async (response, imports) => {
  const host = {...imports.host};
  for (const name of ['len', 'read', 'write', 'truncate', 'flush']) {
    const call = imports.host[name];
    host[name] = (...args) => {
      if (!current) return call(...args);
      const start = performance.now();
      const result = call(...args);
      const took = performance.now() - start;
      [current.files, current[name], current.ms[name]] = [current.files + took, current[name] + 1, (current.ms[name] ?? 0) + took];
      // Raw files 0 and 1 are the manifest's slots: the others hold the runs and the logs.
      // A call reads the slots for its writer check, so their calls are that check's.
      if (args[0] <= 1) [current.slots, current.slot] = [current.slots + took, current.slot + 1];
      // A flush is of a slot, of a log or a run, or of a pool step: a pool file's unit is
      // written at its start, and a file taken back is cut to nothing.
      if (name === 'truncate' || (name === 'write' && Number(args[1]) === 0)) current.stepped[args[0]] = true;
      if (name === 'flush') {
        const kind = args[0] <= 1 ? 0 : current.stepped[args[0]] ? 2 : 1;
        [current.flushed[kind], current.flushing[kind]] = [current.flushed[kind] + 1, current.flushing[kind] + took];
      }
      if (name === 'write' && args[0] > 1) [current.out, current.at, current.wrote] = [args[0], current.at ?? Number(args[1]), current.wrote + args[3]];
      if (name === 'read' && args[0] > 1) current.inputs[args[0]] = Math.max(current.inputs[args[0]] ?? 0, Number(args[1]) + args[3]);
      return result;
    };
  }
  const {instance, module} = await real(response, {...imports, host});
  const exports = {...instance.exports};
  exports.maintain = handle => {
    current = {ms: {}, files: 0, slots: 0, slot: 0, served: 0, debt, len: 0, read: 0, write: 0, truncate: 0, flush: 0, wrote: 0, inputs: {},
      stepped: {}, flushed: [0, 0, 0], flushing: [0, 0, 0]};
    const start = performance.now();
    const code = instance.exports.maintain(handle);
    current.whole = performance.now() - start;
    log.push(last = current);
    current = undefined;
    debt = 0;
    return code;
  };
  // The worker asks the debt before a call of its own and reads the pool's step after any.
  exports.debt = handle => {
    const start = performance.now(), owed = instance.exports.debt(handle);
    debt += performance.now() - start;
    return owed;
  };
  exports.served = handle => {
    const start = performance.now(), code = instance.exports.served(handle);
    if (last) last.served = performance.now() - start;
    last = undefined;
    return code;
  };
  return {instance: {exports}, module};
};
const serve = self.onmessage;
self.onmessage = event => event.data?.parts
  ? self.postMessage({parts: log.splice(0), isolated: self.crossOriginIsolated})
  : serve(event);
