import {fileImports, fileSystem, refusal, refuse} from '../web-host/file-layer.mjs';

const kinds = [null, 'KeyOutOfBounds', 'ReservedKey', 'BatchOutOfBounds', 'Superseded', 'Busy',
  'Full', 'HostFailure', 'NotAByteStore', 'UnsupportedFormat', 'CannotRecover'];
const max = 0xffffffffffffffffn;

function uint(value) {
  if (typeof value !== 'bigint' || value < 0n || value > max) throw TypeError('expected an unsigned store integer');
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

function request(data, source) {
  if (source) {
    switch (data.op) {
      case 'resume': return [0, record(data.source)];
      case 'lookup': return [1, record(data.collection, data.key)];
      case 'apply': return [2, data.bytes];
    }
  } else {
    switch (data.op) {
      case 'get': return [3, data.bytes];
      case 'commit':
        if (typeof data.strict !== 'boolean') throw TypeError('commit needs a durability');
        if (data.strict && data.bytes?.length === 4 && data.bytes.every(byte => byte === 0)) return [6, data.bytes];
        return [data.strict ? 4 : 5, data.bytes];
    }
  }
  throw TypeError('unknown collection worker operation');
}

export function serve(scope) {
  const directory = fileSystem(scope), turn = new MessageChannel();
  const pending = new Map();
  let current, grant, opening, serial = 0, timer;
  const arrivals = () => new Promise(resolve => {
    turn.port1.onmessage = resolve;
    turn.port2.postMessage(null);
  });

  function endGrant() {
    if (!grant) return;
    const ended = grant;
    grant = undefined;
    ended.port.postMessage({ended: true});
    ended.port.close();
    for (const [ticket, target] of pending) if (target.grant === ended) pending.delete(ticket);
  }

  function release(state) {
    clearTimeout(timer);
    endGrant();
    pending.clear();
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
    const host = {...fileImports(() => state.files, (ptr, length) => view(state, ptr, length)), visit: () => 0};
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
    if (current || opening) refuse('Busy', destroy ? {} : {duringRepair: false});
    const state = {read: performance.now()};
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
        check(state, destroy ? wasm.destroy(raw) : wasm.open(raw, epoch), !destroy);
        state.files.info.fresh = fields(state)[0] !== 0n;
        const step = preparation(state, wasm.served(raw));
        if (!destroy) {
          current = state;
          return {value: state.files.info, preparation: step};
        }
        return {value: null, preparation: step};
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
    if (target.grant && target.grant !== grant) return;
    const value = reply.value;
    target.port.postMessage({id: target.id, ...reply}, value instanceof Uint8Array ? [value.buffer] : []);
  }

  function deliver(state, closing = false) {
    const {wasm, handle} = state;
    const ticket = wasm.collection_ticket(handle) >>> 0, target = pending.get(ticket);
    pending.delete(ticket);
    if (!target || (closing && target.grant)) return;
    let reply;
    try {
      check(state, wasm.collection_result(handle));
      const [ptr, length] = fields(state), value = ptr ? view(state, ptr, length).slice() : null;
      const step = preparation(state, wasm.collection_preparation(handle));
      reply = {ok: true, value, ...(step && {preparation: step})};
      if (target.resume) target.grant.resumed = true;
    } catch (error) { reply = {ok: false, refusal: refusal(error)}; }
    send(target, reply);
  }

  async function refresh(state) {
    await state.files.refresh().catch(() => {});
    state.read = performance.now();
  }

  async function pump(state) {
    if (state.running) return;
    state.running = true;
    try {
      while (current === state) {
        const step = state.wasm.collection_step(state.handle);
        if (!step) break;
        if (step === 2) deliver(state);
        if (step === 3 || performance.now() - state.read >= 1000) await refresh(state);
        await arrivals();
      }
      if (current === state && !state.resting) timer = setTimeout(() => {
        state.resting = true;
        state.wasm.collection_settle(state.handle);
        pump(state);
      }, 250);
    } catch (error) {
      state.failed = refusal(error);
      for (const target of pending.values()) send(target, {ok: false, refusal: state.failed});
      pending.clear();
    } finally { state.running = false; }
  }

  function enqueue(state, data, target) {
    if (!state) refuse('HostFailure', {reason: 'open the byte store first'});
    if (state.failed) throw state.failed;
    const [op, bytes] = request(data, target.grant);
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
    state.resting = false;
    pump(state);
  }

  function connect(port) {
    if (!current || grant) {
      port.postMessage({ended: true});
      port.close();
      return;
    }
    const bound = grant = {port, resumed: false};
    port.onmessage = ({data}) => {
      if (grant !== bound) return;
      const resume = data?.op === 'resume', target = {port, grant: bound, id: data?.id, resume};
      try {
        if (!resume && !bound.resumed) refuse('HostFailure', {reason: 'resume the source at the start of its grant'});
        enqueue(current, data, target);
      } catch (error) { send(target, {ok: false, refusal: refusal(error)}); }
    };
  }

  scope.onmessage = async ({data}) => {
    const target = {id: data?.id, port: scope};
    try {
      switch (data?.op) {
        case 'grant': connect(data.port); return;
        case 'open':
        case 'destroy': {
          const {value, preparation} = await open(data, data.op === 'destroy');
          send(target, {ok: true, value, ...(preparation && {preparation})});
          if (current) pump(current);
          return;
        }
        case 'close': {
          const state = current;
          if (!state) refuse('HostFailure', {reason: 'open the byte store first'});
          try {
            if (!state.failed) {
              if (state.wasm.collection_closing(state.handle)) deliver(state, true);
              check(state, state.wasm.close(state.raw));
            }
          }
          finally { release(state); }
          send(target, {ok: true, value: null});
          return;
        }
        default: enqueue(current, data, target);
      }
    } catch (error) { send(target, {ok: false, refusal: refusal(error)}); }
  };
}

// The caller ends this endpoint when its owner loses the grant or retires its worker.
export function sourceGrant(worker) {
  const {port1, port2} = new MessageChannel(), pending = new Map();
  let ended = false, id = 0;
  const end = () => {
    ended = true;
    port1.close();
    worker.removeEventListener('error', end);
    for (const resolve of pending.values()) resolve({unknown: true});
    pending.clear();
  };
  port1.onmessage = ({data}) => {
    if (data.ended) return end();
    const resolve = pending.get(data.id);
    pending.delete(data.id);
    resolve?.(data);
  };
  worker.addEventListener('error', end);
  try { worker.postMessage({op: 'grant', port: port2}, [port2]); }
  catch { port2.close(); end(); }
  return {
    end,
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
