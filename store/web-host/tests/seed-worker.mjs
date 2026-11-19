import {fileImports, fileSystem} from '../file-layer.mjs';
import {serve} from '../session.mjs';

const defect = new URL(location.href).searchParams.get('seed');
if (defect === 'stale-lookup') {
  const get = FileSystemDirectoryHandle.prototype.getFileHandle;
  let first = true;
  FileSystemDirectoryHandle.prototype.getFileHandle = async function (name, options) {
    const entry = await get.call(this, name, options);
    if (name === '0' && !options && first) {
      first = false;
      throw new DOMException('The lease appeared after lookup', 'NotFoundError');
    }
    return entry;
  };
}
const memoryScope = {navigator};
const browserFiles = fileSystem(defect === 'memory' ? memoryScope : self);
const volatileFiles = fileSystem(memoryScope);
let counts;
// The open store's files, and the manifest slots as they were when a test closed its handles.
let current;
const stale = new Map();

function makeFiles() {
  return async (name, create) => {
    const files = await browserFiles(name, create);
    if (!files) return null;
    current = files;
    if (defect === 'needed') {
      const acquire = files.acquire;
      files.acquire = (number, entry) => number < 3 ? acquire(number, entry) : undefined;
    }
    if (defect === 'finished') files.remove = () => {};
    if (defect === 'cleanup') files.remove = () => { throw Error('removal was interrupted'); };
    if (defect === 'second') {
      const load = files.load;
      files.load = async () => {
        try { await load(); }
        catch (error) {
          if (error.kind !== 'Busy') throw error;
          files.release();
          const shadow = await volatileFiles(name, true);
          await shadow.load();
          Object.assign(files, shadow);
        }
      };
    }
    return files;
  };
}

function imports(files, view, words) {
  const host = fileImports(files, view, words);
  const write = host.write;
  if (defect === 'unfenced') {
    // The writer check reads both slots. Answer it from the copies this writer last saw.
    const {len, read} = host;
    host.len = file => stale.has(file) ? BigInt(stale.get(file).length) : len(file);
    host.read = (file, at, ptr, count) => {
      const slot = stale.get(file);
      if (!slot) return read(file, at, ptr, count);
      if (Number(at) + count > slot.length) return -2;
      view(ptr, count).set(slot.subarray(Number(at), Number(at) + count));
      return 0;
    };
  }
  if (defect === 'offset') host.write = (file, at, ptr, count) => write(file, file > 1 && at > 0n ? at + 1n : at, ptr, count);
  if (defect === 'inventory') {
    const inventory = host.inventory;
    host.inventory = (ptr, cap) => {
      const omitted = files().handles.get(20);
      files().handles.delete(20);
      try { return inventory(ptr, cap); }
      finally { if (omitted) files().handles.set(20, omitted); }
    };
  }
  const counted = Object.fromEntries(Object.entries(host).map(([name, call]) => [name, (...args) => {
    if (counts) counts.calls[name] = (counts.calls[name] ?? 0) + 1;
    return call(...args);
  }]));
  const read = counted.read;
  counted.read = (...args) => {
    if (counts) counts.readBytes += args[3];
    if (defect === 'batch-reads' && counts) read(...args);
    return read(...args);
  };
  const flush = counted.flush;
  if (defect === 'calls') counted.flush = file => { counted.len(file); return flush(file); };
  return counted;
}

const instantiate = WebAssembly.instantiateStreaming;
WebAssembly.instantiateStreaming = async (response, {host}) => {
  const visit = host.visit;
  host.visit = (...args) => {
    if (counts) counts.calls.visit = (counts.calls.visit ?? 0) + 1;
    return visit(...args);
  };
  const product = await instantiate(response, {host});
  if (defect !== 'batch-views' && defect !== 'batch-views-missing') return product;
  const wasm = product.instance.exports;
  return {instance: {exports: {...wasm, get_many(session) {
    const tag = wasm.get_many(session);
    if (tag) return tag;
    const [ptr, count] = new BigUint64Array(wasm.memory.buffer, wasm.details(session), 3);
    const entries = new DataView(wasm.memory.buffer, Number(ptr), Number(count) * 8);
    if (count !== 2n || entries.getUint32(0, true) !== 0 || entries.getUint32(4, true) !== 0xffffffff ||
        entries.getUint32(8, true) !== 0 || entries.getUint32(12, true) !== 0) {
      throw Error('batch descriptors do not distinguish missing from empty by length');
    }
    if (defect === 'batch-views-missing') entries.setUint32(4, 0, true);
    return tag;
  }}}};
};

let dispatch;
const set = Uint8Array.prototype.set;
Uint8Array.prototype.set = function (bytes, offset) {
  if (counts) {
    counts.copies += 1;
    counts.bytes += bytes.byteLength;
    if (defect === 'copies') {
      counts.copies += 1;
      counts.bytes += bytes.byteLength;
      set.call(this, bytes, offset);
    }
  }
  return set.call(this, bytes, offset);
};

serve({
  set onmessage(run) { dispatch = run; },
  postMessage(reply, transfers) {
    if (counts) {
      reply.counts = counts;
      counts = undefined;
    }
    self.postMessage(reply, transfers);
  },
}, makeFiles, imports);

self.onmessage = async event => {
  const {data} = event;
  if (data.op === 'probe') {
    const files = await browserFiles(data.name, true);
    try {
      await files.load();
      await files.acquire(9);
      const buffer = Uint8Array.of(11, 22, 33, 44, 55, 66);
      const host = fileImports(() => files, (ptr, count) => buffer.subarray(ptr, ptr + count), () => {});
      const wrote = host.write(9, 4n, 0, 2);
      const read = host.read(9, 4n, 2, 2);
      let eof = host.read(9, 5n, 4, 2);
      if (defect === 'eof' && eof === -2) {
        buffer[5] = 0;
        eof = 0;
      }
      const empty = host.read(9, 7n, 4, 0);
      self.postMessage({id: data.id, ok: true, value: {wrote, read, eof, empty, buffer}});
    } catch (error) {
      self.postMessage({id: data.id, ok: false, refusal: {kind: error.name, reason: error.message}});
    } finally {
      files.release();
    }
  } else if (data.op === 'park') {
    // Close every handle and keep the session: a writer whose handles are gone.
    for (const [number, handle] of current.handles) {
      if (number < 2) {
        const slot = new Uint8Array(handle.getSize());
        handle.read(slot, {at: 0});
        stale.set(number, slot);
      }
      if (number !== 0) handle.close();
    }
    current.handles.get(0).close();
    current.handles.clear();
    self.postMessage({id: data.id, ok: true, value: null});
  } else if (data.op === 'unpark') {
    // Take the lease, then a handle on every numbered file the directory holds now.
    try {
      const directory = await (await navigator.storage.getDirectory()).getDirectoryHandle(data.name);
      const numbers = [];
      for await (const name of directory.keys()) numbers.push(Number(name));
      for (const number of numbers.sort((a, b) => a - b)) {
        await current.acquire(number, await directory.getFileHandle(String(number)));
      }
      self.postMessage({id: data.id, ok: true, value: numbers});
    } catch (error) {
      current.release();
      self.postMessage({id: data.id, ok: false, refusal: {kind: error.kind ?? error.name, reason: error.message}});
    }
  } else if (data.hold) {
    self.postMessage({id: data.id, held: true});
  } else {
    if (data.count) counts = {calls: {}, copies: 0, bytes: 0, readBytes: 0};
    dispatch(event);
  }
};
