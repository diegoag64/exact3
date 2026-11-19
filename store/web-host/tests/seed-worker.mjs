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

function makeFiles() {
  return async (name, create) => {
    const files = await browserFiles(name, create);
    if (!files) return null;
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
  } else if (data.hold) {
    self.postMessage({id: data.id, held: true});
  } else {
    if (data.count) counts = {calls: {}, copies: 0, bytes: 0, readBytes: 0};
    dispatch(event);
  }
};
