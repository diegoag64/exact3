const query = new URL(location.href).searchParams;

if (query.has('memory')) {
  navigator.storage.getDirectory = () => Promise.reject(new DOMException('test memory grant', 'UnknownError'));
}

if (query.has('cut')) {
  const handle = FileSystemSyncAccessHandle.prototype, saved = new WeakMap();
  const {read, write, truncate, flush, close} = handle;
  function remember(file) {
    if (saved.has(file)) return;
    const before = new Uint8Array(file.getSize());
    if (before.length && read.call(file, before, {at: 0}) !== before.length) throw Error('short durable image');
    saved.set(file, before);
  }
  handle.write = function (...args) {
    remember(this);
    return write.apply(this, args);
  };
  handle.truncate = function (...args) {
    remember(this);
    return truncate.apply(this, args);
  };
  handle.flush = function () {
    const went = flush.call(this);
    saved.delete(this);
    return went;
  };
  handle.close = function () {
    const before = saved.get(this);
    if (before) {
      truncate.call(this, before.length);
      if (before.length && write.call(this, before, {at: 0}) !== before.length) throw Error('short restore at crash');
      flush.call(this);
      self.postMessage({loose: 1});
    }
    return close.call(this);
  };
}

const serve = self.onmessage;
if (query.has('trap')) {
  const instantiate = WebAssembly.instantiateStreaming, post = MessagePort.prototype.postMessage;
  let gate, armed, trip = false;
  WebAssembly.instantiateStreaming = async (...args) => {
    const {instance, module} = await instantiate(...args), exports = {...instance.exports};
    const {collection_step, collection_push, collection_raw, debt} = exports;
    exports.collection_push = (handle, ticket) => {
      const result = collection_push(handle, ticket);
      if (armed) self.postMessage({queued: ticket});
      return result;
    };
    exports.collection_step = handle => {
      if (trip) {
        trip = false;
        throw Error('maintenance trap at the file boundary');
      }
      const step = collection_step(handle);
      if (!armed && (step === 1 || step === 4) && debt(collection_raw(handle), 0) === 1) {
        armed = true;
        self.postMessage({notice: 'armed'});
      }
      return step;
    };
    return {instance: {exports}, module};
  };
  MessagePort.prototype.postMessage = function (message, transfer) {
    if (armed && !trip && !gate && message === null) {
      gate = () => post.call(this, message, transfer);
      return;
    }
    if (query.has('closed') && message?.refusal?.reason?.includes('maintenance trap')) {
      this.close();
      throw new DOMException('the source port was closed', 'InvalidStateError');
    }
    return post.call(this, message, transfer);
  };
  self.onmessage = event => {
    if (event.data.op === 'trip') {
      trip = true;
      gate();
    } else serve(event);
  };
}
if (query.has('quota') || query.has('settle')) {
  const instantiate = WebAssembly.instantiateStreaming, post = MessagePort.prototype.postMessage;
  const settle = query.has('settle');
  let allowance = settle ? 1_000_000n : 4_400_000n;
  let pressure = false, refuseMaintenance = false, stepping = false;
  let readBarrier = false, refreshed = false, gate, phase, rest = 0, refused = 0;
  if (settle) {
    const access = FileSystemSyncAccessHandle.prototype;
    for (const method of ['write', 'truncate', 'flush']) {
      const operate = access[method];
      access[method] = function (...args) {
        if (refuseMaintenance && stepping) throw new DOMException('no room for the maintenance step', 'QuotaExceededError');
        return operate.apply(this, args);
      };
    }
  }
  WebAssembly.instantiateStreaming = async (response, {host}) => {
    const real = host.allowance;
    host.allowance = () => {
      real();
      if (phase === 'barrier') {
        readBarrier = true;
        if (refreshed) return 16_000_000n;
      }
      return allowance;
    };
    const {instance, module} = await instantiate(response, {host}), exports = {...instance.exports};
    const {collection_step, collection_control, collection_raw, debt} = exports;
    exports.collection_control = (handle, op, grant) => {
      if (settle && op === 0 && ++rest === 1) self.postMessage({notice: 'first-settle'});
      return collection_control(handle, op, grant);
    };
    exports.collection_step = handle => {
      stepping = true;
      let step;
      try { step = collection_step(handle); }
      finally { stepping = false; }
      if (pressure && !phase && step === 1 && debt(collection_raw(handle), 0) === 1) {
        phase = 'blocked';
        self.postMessage({notice: 'pressure'});
      }
      if (phase === 'barrier' && readBarrier) {
        self.postMessage({barrierStep: step});
        readBarrier = false;
        refreshed = true;
      }
      if (settle && step === 5) self.postMessage({refused: ++refused});
      return step;
    };
    return {instance: {exports}, module};
  };
  MessagePort.prototype.postMessage = function (message, transfer) {
    if (phase === 'blocked' && message === null) {
      gate = () => post.call(this, message, transfer);
      return;
    }
    return post.call(this, message, transfer);
  };
  self.onmessage = event => {
    const {op, id, limit} = event.data;
    if (op === 'capacity') {
      if (settle) refuseMaintenance = true;
      else { allowance = BigInt(limit); pressure = true; }
      self.postMessage({id, ok: true});
    } else if (op === 'retry-barrier') {
      phase = 'barrier';
      gate();
    } else if (op === 'refusals') self.postMessage({id, ok: true, value: refused});
    else serve(event);
  };
}
if (query.has('uncertain')) {
  const write = FileSystemSyncAccessHandle.prototype.write;
  let armed = false;
  FileSystemSyncAccessHandle.prototype.write = function (...args) {
    if (armed) {
      armed = false;
      throw Error('the append did not establish its outcome');
    }
    return write.apply(this, args);
  };
  self.onmessage = event => {
    if (event.data.op === 'fail-append') {
      armed = true;
      self.postMessage({id: event.data.id, ok: true});
    } else serve(event);
  };
}
if (query.has('batch')) self.onmessage = event => {
  if (event.data.op === 'batch') {
    for (const data of event.data.messages) serve({data});
  } else serve(event);
};
const held = [];
if (query.has('delay')) {
  const post = MessagePort.prototype.postMessage;
  MessagePort.prototype.postMessage = function (message, transfer) {
    if (message?.id === 2 && message.ok) {
      held.push({port: this, message, transfer});
      self.postMessage({notice: 'held'});
      return;
    }
    return post.call(this, message, transfer);
  };
  self.onmessage = event => {
    if (event.data.op === 'release-held') {
      for (const {port, message, transfer} of held.splice(0)) {
        post.call(port, message, transfer);
      }
      return;
    }
    serve(event);
  };
}

if (query.has('fail')) {
  const dispatch = self.onmessage;
  self.onmessage = event => {
    const op = event.data.op;
    if (op === (query.get('at') ?? 'space') || op === 'crash') throw Error('the test failed this worker');
    dispatch(event);
  };
}

if (query.has('order')) {
  const order = [], prototype = FileSystemFileHandle.prototype, take = prototype.createSyncAccessHandle;
  prototype.createSyncAccessHandle = function (...args) {
    const tag = `handle ${this.name}`;
    order.push(tag);
    return take.apply(this, args).then(
      file => (order.push(`${tag} settled`), file),
      error => { order.push(`${tag} refused`); throw error; },
    );
  };
  self.onmessage = event => {
    if (event.data.op === 'order') self.postMessage({id: event.data.id, ok: true, value: order});
    else serve(event);
  };
}
