export function refuse(kind, fields = {}) {
  throw {kind, ...fields};
}

export function refusal(error) {
  if (error?.kind) return error;
  if (error?.name === 'NoModificationAllowedError') return {kind: 'Busy'};
  if (error?.name === 'QuotaExceededError') return {kind: 'Full'};
  if (error?.name === 'TypeMismatchError') return {kind: 'NotAByteStore'};
  return {kind: 'HostFailure', reason: error?.name ? `${error.name}: ${error.message}` : String(error)};
}

async function existing(find) {
  try { return await find(); }
  catch (error) { if (error.name !== 'NotFoundError') throw error; }
}

const unit = 4096;

function memoryFile() {
  let size = 0;
  const pages = new Map();
  function transfer(bytes, at, write) {
    const length = write ? bytes.length : Math.min(bytes.length, Math.max(0, size - at));
    for (let done = 0; done < length;) {
      const index = Math.floor((at + done) / unit), start = (at + done) % unit;
      const count = Math.min(unit - start, length - done);
      let page = pages.get(index);
      if (write) {
        if (!page) pages.set(index, page = new Uint8Array(unit));
        page.set(bytes.subarray(done, done + count), start);
      } else if (page) {
        bytes.set(page.subarray(start, start + count), done);
      } else {
        bytes.fill(0, done, done + count);
      }
      done += count;
    }
    if (write) size = Math.max(size, at + length);
    return length;
  }
  return {
    getSize: () => size,
    read: (out, {at}) => transfer(out, at, false),
    write: (bytes, {at}) => transfer(bytes, at, true),
    truncate(length) {
      if (length < size) {
        for (const index of pages.keys()) if (index >= Math.ceil(length / unit)) pages.delete(index);
        if (length % unit) pages.get(Math.floor(length / unit))?.fill(0, length % unit);
      }
      size = length;
    },
    flush() {}, close() {},
  };
}

// Raw file 0 and 1 are the manifest's slots, and the pool's files follow. These names are
// made once, at the first open: the module then holds each numbered file in a pool file.
const fixed = index => index < 2 ? String(index) : `p${index - 2}`;

async function namesOf(directory) {
  const found = new Map();
  for await (const [name, file] of directory.entries()) {
    const index = name[0] === 'p' ? Number(name.slice(1)) + 2 : Number(name);
    if (file.kind !== 'file' || index !== (index >>> 0) || fixed(index) !== name) refuse('NotAByteStore');
    found.set(index, file);
  }
  return found;
}

export function fileSystem(scope) {
  const memory = new Map();
  const storage = scope.navigator.storage;
  const opfs = typeof storage?.getDirectory === 'function' &&
    typeof scope.FileSystemFileHandle?.prototype.createSyncAccessHandle === 'function';
  return async function directoryFiles(name, create) {
    const root = opfs ? await storage.getDirectory() : null;
    const directory = root && await existing(() => root.getDirectoryHandle(name, {create}));
    if (opfs && !directory) return null;
    if (!opfs && !memory.has(name) && create) memory.set(name, new Map());
    const saved = memory.get(name);
    if (!opfs && !saved) return null;
    const handles = new Map();
    const files = {
      handles,
      // The names this worker made. After a first open that completed it makes none.
      made: 0,
      info: {storage: opfs ? 'opfs' : 'memory', allowance: null, persisted: false, durable: false},
      async acquire(index, entry) {
        if (handles.has(index)) return;
        if (!opfs) {
          if (!saved.has(index)) saved.set(index, memoryFile());
          handles.set(index, saved.get(index));
          return;
        }
        if (!entry) {
          // File System Standard §2.4.2 and §2.6.5 give a visible directory
          // entry and a content flush, without a crash guarantee for the name.
          // Await creation and look the name up before use. Report durability
          // as unverified even on a persisted origin.
          await directory.getFileHandle(fixed(index), {create: true});
          entry = await directory.getFileHandle(fixed(index));
          files.made++;
        }
        try { handles.set(index, await entry.createSyncAccessHandle()); }
        catch (error) {
          // WebKit reports contention as InvalidStateError on a bucket file.
          if (error.name === 'InvalidStateError' || error.name === 'NoModificationAllowedError') refuse('Busy');
          throw error;
        }
      },
      // The pool was too small: one more name, which later opens find.
      grow: () => files.acquire(handles.size),
      release() {
        for (const [index, handle] of handles) if (index !== 0) handle.close();
        handles.get(0)?.close();
        handles.clear();
      },
      async load(pool) {
        let found = saved;
        if (opfs) {
          const lease = await existing(() => directory.getFileHandle('0'));
          const initial = lease ? null : await namesOf(directory);
          if (initial?.size && !initial.has(0)) refuse('CannotRecover', {reason: 'manifest file 0 is missing'});
          await files.acquire(0, lease ?? initial?.get(0));
          found = await namesOf(directory);
          if (!found.has(1) && (found.size !== 1 || handles.get(0).getSize() !== 0)) {
            refuse('CannotRecover', {reason: 'manifest file 1 is missing'});
          }
        }
        // A name that is missing is made again, empty: a file the manifest names is then
        // missing from the pool, and the store refuses to open.
        const count = Math.max(2 + pool, ...[...found.keys()].map(index => index + 1));
        for (let index = 0; index < count; index++) await files.acquire(index, opfs && found.get(index));
        if (!opfs) return;
        const [estimate, persisted] = await Promise.all([storage.estimate?.(), storage.persisted?.()]);
        const {quota, usage} = estimate ?? {};
        files.info.persisted = persisted ?? null;
        if (Number.isSafeInteger(quota) && Number.isSafeInteger(usage)) {
          let allowance = BigInt(Math.max(0, quota - usage));
          for (const handle of handles.values()) allowance += BigInt(handle.getSize());
          files.info.allowance = allowance;
        }
      },
    };
    return files;
  };
}

export function fileImports(files, view) {
  function call(index, operation) {
    const handle = files().handles.get(index >>> 0);
    // A worker whose handles are gone cannot read the store. It says so, not that a file is missing.
    if (!handle) return -4;
    try { return operation(handle); }
    catch (error) { return error.name === 'QuotaExceededError' ? -3 : -4; }
  }
  function offset(at) {
    if (at < 0n || at > BigInt(Number.MAX_SAFE_INTEGER)) throw RangeError('file offset');
    return Number(at);
  }
  return {
    len: file => BigInt(call(file, handle => handle.getSize())),
    read: (file, at, ptr, count) => call(file, handle => {
      const start = offset(at);
      if (count === 0) return start <= handle.getSize() ? 0 : -2;
      return handle.read(view(ptr, count), {at: start}) === (count >>> 0) ? 0 : -2;
    }),
    write: (file, at, ptr, count) => call(file, handle =>
      handle.write(view(ptr, count), {at: offset(at)}) === (count >>> 0) ? 0 : -3),
    truncate: (file, length) => call(file, handle => { handle.truncate(offset(length)); return 0; }),
    flush: file => call(file, handle => { handle.flush(); return 0; }),
    files: () => files().handles.size - 2,
    allowance: () => files().info.allowance ?? -1n,
  };
}
