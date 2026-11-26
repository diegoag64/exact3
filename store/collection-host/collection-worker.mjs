import {fileImports, fileSystem, refusal, refuse} from '../web-host/file-layer.mjs';

const kinds = [null, 'KeyOutOfBounds', 'ReservedKey', 'BatchOutOfBounds', 'Superseded', 'Busy',
  'Full', 'HostFailure', 'NotAByteStore', 'UnsupportedFormat', 'CannotRecover'];
function uint(value) {
  if (typeof value !== 'bigint' || value < 0n || value > 0xffffffffffffffffn) throw TypeError('expected an unsigned store integer');
  return value;
}

function record(id, suffix = new Uint8Array()) {
  if (!Number.isInteger(id) || id < 0 || id > 0xffffffff) throw TypeError('expected a collection or source ID');
  if (!(suffix instanceof Uint8Array)) throw TypeError('expected encoded lookup key bytes');
  const bytes = new Uint8Array(4 + suffix.length);
  new DataView(bytes.buffer).setUint32(0, id);
  bytes.set(suffix, 4);
  return bytes;
}

function sourceRequest(data) {
  switch (data.op) {
    case 'resume': return [0, record(data.source)];
    case 'lookup': return [1, record(data.collection, data.key)];
    case 'apply': return [2, data.bytes];
    default: throw TypeError(`unknown source operation ${data.op}`);
  }
}

export function serve(scope) {
  const directory = fileSystem(scope), turn = new MessageChannel();
  const pending = new Map();
  let current, grant, opening, serial = 0, timer;
  const arrivals = () => new Promise(resolve => {
    turn.port1.onmessage = resolve;
    turn.port2.postMessage(null);
  });

  function endGrant(state) {
    if (!grant) return;
    const ended = grant;
    grant = undefined;
    try { ended.port.postMessage({ended: true}); } catch {}
    ended.port.close();
    for (const [ticket, target] of pending) if (target.grant === ended) pending.delete(ticket);
    if (state && !state.failed) state.wasm.collection_control(state.handle, 2, 0n);
  }

  function release(state) {
    clearTimeout(timer);
    current = undefined;
    if (state.handle && !state.failed) state.wasm.collection_drop(state.handle);
    state.files?.release();
  }

  function view(state, ptr, length) {
    return new Uint8Array(state.wasm.memory.buffer, Number(ptr) >>> 0, Number(length) >>> 0);
  }

  function fields({wasm, raw}) {
    return new BigUint64Array(wasm.memory.buffer, wasm.details(raw) >>> 0, 3);
  }

  function check(state, code, opening = false) {
    if (!code) return;
    const [first, second, repair] = fields(state), kind = kinds[code];
    const detail = opening ? {duringRepair: repair !== 0n} : {};
    switch (kind) {
      case 'KeyOutOfBounds': detail.bytes = Number(first); break;
      case 'Superseded': Object.assign(detail, {requested: first, recorded: second}); break;
      case 'UnsupportedFormat': detail.version = Number(first); break;
      case 'HostFailure':
      case 'CannotRecover': detail.reason = new TextDecoder().decode(view(state, first, second)); break;
    }
    refuse(kind, detail);
  }

  function preparation(state, code) {
    try { check(state, code); }
    catch (error) { return refusal(error); }
  }

  async function ready(state, options) {
    const host = fileImports(() => state.files, (ptr, length) => view(state, ptr, length));
    const response = await fetch(new URL('./collection.wasm', import.meta.url));
    if (!response.ok) throw Error(`could not load collection module (${response.status})`);
    const {instance} = await WebAssembly.instantiateStreaming(response, {host});
    const wasm = state.wasm = instance.exports;
    state.handle = wasm.collection_new();
    state.raw = wasm.collection_raw(state.handle);
    if (options !== undefined) {
      const {sliceBytes, freezeBytes, levelRatio, backpressureBytes} = options;
      if (!Number.isInteger(sliceBytes) || sliceBytes < 0 || sliceBytes > 0xffffffff) throw TypeError('sliceBytes must be a u32');
      check(state, wasm.options(state.raw, sliceBytes, uint(freezeBytes), uint(levelRatio), uint(backpressureBytes)));
    }
    return wasm.pool();
  }

  async function open({name, epoch, options}, destroy) {
    if (current?.failed) throw current.failed;
    if (current || opening) refuse('Busy', destroy ? {} : {duringRepair: false});
    const state = {read: performance.now(), delay: 250};
    opening = true;
    let module;
    try {
      if (typeof name !== 'string' || !name.length || name === '.' || name === '..' || /[/\\\0]/.test(name)) throw TypeError('use one directory component for the store name');
      if (!destroy) uint(epoch);
      module = ready(state, options);
      module.catch(() => {});
      state.files = await directory(name, !destroy && module);
      await (state.files ? state.files.load(module).finally(() => module) : module);
      if (state.files) {
        const {wasm, raw} = state;
        check(state, destroy ? wasm.destroy(raw) : wasm.collection_open(state.handle, epoch), !destroy);
        state.files.info.fresh = fields(state)[0] !== 0n;
        if (!destroy) current = state;
        return {value: destroy ? null : state.files.info, preparation: preparation(state, wasm.served(raw))};
      }
      return {value: null};
    } catch (error) {
      await module?.catch(() => {});
      const detail = refusal(error);
      if (!destroy) detail.duringRepair ??= false;
      throw detail;
    } finally {
      opening = false;
      if (current !== state) release(state);
    }
  }

  function send(target, reply) {
    const value = reply.value;
    try {
      target.port.postMessage({id: target.id, ...reply}, value instanceof Uint8Array ? [value.buffer] : []);
    } catch (error) {
      if (!target.grant) throw error;
    }
  }

  function result(state, target) {
    const {wasm, handle} = state;
    try {
      check(state, wasm.collection_result(handle));
      const [ptr, length] = fields(state), value = ptr ? view(state, ptr, length).slice() : null;
      const step = preparation(state, wasm.collection_preparation(handle));
      if (target.resume) target.grant.resumed = true;
      return {ok: true, value, ...(step && {preparation: step})};
    } catch (error) { return {ok: false, refusal: refusal(error)}; }
  }

  function fail(state, reason) {
    state.failed = {kind: 'HostFailure', reason};
    for (const target of pending.values()) send(target, target.reply ?? {ok: false, refusal: state.failed});
    pending.clear();
  }

  function close(state) {
    let reply = {ok: true, value: null};
    endGrant();
    try {
      if (!state.failed) check(state, state.wasm.close(state.raw));
    } catch (error) { reply = {ok: false, refusal: refusal(error)}; }
    finally { release(state); }
    send(state.closing, reply);
  }

  async function pump(state) {
    if (state.running) return;
    state.running = true;
    try {
      while (!state.failed) {
        const step = state.wasm.collection_step(state.handle);
        if (!step) break;
        if (step === 2 || step === 4) {
          const ticket = state.wasm.collection_ticket(state.handle) >>> 0, target = pending.get(ticket);
          if (step === 4) target.reply = result(state, target);
          else {
            pending.delete(ticket);
            send(target, target.reply ?? result(state, target));
          }
        }
        if (step === 5) {
          state.delay = state.retried ? 0 : 5000;
          state.retried = true;
        }
        if (step === 6) {
          endGrant();
          fail(state, 'the collection commit did not establish its outcome; close the store and open it again');
          break;
        }
        if (step === 3 || step === 5 || performance.now() - state.read >= 1000) {
          await state.files.refresh().catch(() => {});
          state.read = performance.now();
        }
        await arrivals();
      }
    } catch (error) {
      fail(state, `the worker's own maintenance call did not return (${error}): close the store and open it again`);
    } finally { state.running = false; }
    if (state.closing) close(state);
    else if (!state.failed && state.delay) timer = setTimeout(() => {
      state.delay = 0;
      state.wasm.collection_control(state.handle, 0, 0n);
      pump(state);
    }, state.delay);
  }

  function enqueue(state, [op, bytes], target) {
    if (!state) refuse('HostFailure', {reason: 'open the byte store first'});
    if (state.failed) throw state.failed;
    if (state.closing) refuse('HostFailure', {reason: 'wait for close and open the store again'});
    if (!(bytes instanceof Uint8Array)) throw TypeError('expected request bytes');
    const {wasm, raw, handle} = state;
    const ptr = wasm.input(raw, bytes.length + 1);
    if (!ptr) refuse('Full');
    const input = view(state, ptr, bytes.length + 1);
    input[0] = op;
    input.set(bytes, 1);
    if (pending.size === 0) serial = 0;
    if (serial === 0xffffffff) refuse('Busy');
    const ticket = ++serial;
    check(state, wasm.collection_push(handle, ticket));
    pending.set(ticket, target);
    clearTimeout(timer);
    state.delay = 250;
    state.retried = false;
    pump(state);
  }

  function connect({port, key}) {
    if (!current || current.failed || current.closing || grant) {
      port.postMessage({ended: true});
      port.close();
      return;
    }
    current.wasm.collection_control(current.handle, 3, key);
    const bound = grant = {port, key, resumed: false};
    port.onmessage = ({data}) => {
      if (grant !== bound || current.closing) return;
      const resume = data?.op === 'resume', target = {port, grant: bound, id: data?.id, resume};
      try {
        if (!resume && !bound.resumed) refuse('HostFailure', {reason: 'resume the source at the start of its grant'});
        enqueue(current, sourceRequest(data), target);
      } catch (error) { send(target, {ok: false, refusal: refusal(error)}); }
    };
  }

  scope.onmessage = async ({data}) => {
    const target = {id: data?.id, port: scope};
    try {
      switch (data?.op) {
        case 'grant': connect(data); return;
        case 'grant-end': if (grant?.key === data.key) endGrant(current); return;
        case 'open':
        case 'destroy': {
          const {value, preparation} = await open(data, data.op === 'destroy');
          send(target, {ok: true, value, ...(preparation && {preparation})});
          if (current) pump(current);
          return;
        }
        case 'close': {
          const state = current;
          if (!state || state.closing) refuse('HostFailure', {reason: 'open the byte store before closing it'});
          if (!state.failed) state.wasm.collection_control(state.handle, 1, 0n);
          state.closing = target;
          clearTimeout(timer);
          pump(state);
          return;
        }
        case 'commit':
          if (data.strict === true && data.bytes instanceof Uint8Array &&
              data.bytes.length === 4 && data.bytes.every(byte => byte === 0)) {
            enqueue(current, [3, data.bytes], target);
            return;
          }
      }
      refuse('HostFailure', {reason: `${data?.op}: this worker serves a collection; use the source port`});
    } catch (error) { send(target, {ok: false, refusal: refusal(error)}); }
  };
}

export function sourceGrant(worker) {
  const {port1, port2} = new MessageChannel(), pending = new Map();
  const key = crypto.getRandomValues(new BigUint64Array(1))[0], terminate = worker.terminate;
  let ended = false, id = 0;
  const end = (notify = false) => {
    if (ended) return;
    ended = true;
    if (notify) try { worker.postMessage({op: 'grant-end', key}); } catch {}
    if (worker.terminate === stop) worker.terminate = terminate;
    port1.close();
    worker.removeEventListener('error', lost);
    for (const resolve of pending.values()) resolve({unknown: true});
    pending.clear();
  };
  const lost = () => end(), stop = () => { end(); terminate.call(worker); };
  worker.terminate = stop;
  port1.onmessage = ({data}) => {
    if (data.ended) return end();
    const resolve = pending.get(data.id);
    pending.delete(data.id);
    resolve?.(data);
  };
  worker.addEventListener('error', lost);
  try { worker.postMessage({op: 'grant', key, port: port2}, [port2]); }
  catch { port2.close(); end(); }
  return {
    end: () => end(true),
    call(op, fields, transfer = []) {
      if (ended) return Promise.resolve({unknown: true});
      const ticket = ++id;
      return new Promise(resolve => {
        try {
          port1.postMessage({op, ...fields, id: ticket}, transfer);
          pending.set(ticket, resolve);
        } catch (error) { resolve({ok: false, refusal: refusal(error)}); }
      });
    },
  };
}

if (typeof WorkerGlobalScope !== 'undefined' && self instanceof WorkerGlobalScope) serve(self);
