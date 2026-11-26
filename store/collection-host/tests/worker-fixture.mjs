import '../collection-host/collection-worker.mjs';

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
const held = [];
let latest;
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
    if (event.data.op === 'grant') latest = event.data.port;
    if (event.data.op === 'release-held') {
      for (const {port, message, transfer} of held.splice(0)) {
        post.call(query.has('shared') ? latest : port, message, transfer);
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
