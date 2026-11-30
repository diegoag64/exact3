export function refuse(kind, fields = {}) {
  throw {kind, ...fields};
}

export function refusal(error) {
  if (error?.kind) return error;
  const kind = {NoModificationAllowedError: 'Busy', QuotaExceededError: 'Full', TypeMismatchError: 'NotAByteStore'}[error?.name];
  if (typeof kind === 'string') return {kind};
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

async function namesOf(directory, pool) {
  const found = new Map();
  for await (const [name, file] of directory.entries()) {
    const index = name[0] === 'p' ? Number(name.slice(1)) + 2 : Number(name);
    if (file.kind !== 'file' || index >>> 0 !== index || !(index < 2 + await pool) || fixed(index) !== name) refuse('NotAByteStore');
    found.set(index, file);
  }
  return found;
}

export function fileSystem(scope) {
  const memory = new Map(), origin = new Set();
  const storage = scope.navigator.storage;
  const opfs = typeof storage?.getDirectory === 'function' &&
    typeof scope.FileSystemFileHandle?.prototype.createSyncAccessHandle === 'function';
  // `create` is false, or settles once the module is accepted: a directory is made after that.
  return async function directoryFiles(name, create) {
    // A private window has the call and refuses it, Firefox by the first of these names and
    // WebKit by the second: a worker's first accepted open of a name then takes its memory,
    // and its store of that name stays the kind that open took. Any other call so refused fails.
    const root = !memory.has(name) && opfs && await storage.getDirectory().catch(error =>
      create && !origin.has(name) && /^(Security|Unknown)Error$/.test(error.name) ? null : Promise.reject(error));
    if (root && create) Promise.resolve(create).then(() => origin.add(name), () => {});
    const directory = root && (await existing(() => root.getDirectoryHandle(name)) ??
      (create && (await create, await root.getDirectoryHandle(name, {create: true}))));
    if (root && !directory) return null;
    if (!root && !memory.has(name) && create) memory.set(name, (await create, new Map()));
    const saved = memory.get(name);
    if (!root && !saved) return null;
    const handles = new Map();
    const files = {
      handles,
      // `made` is the names this open made: every fixed name at a first open, and none after.
      info: {storage: root ? 'opfs' : 'memory', allowance: null, persisted: false, durable: false, made: 0},
      async acquire(index, entry) {
        if (handles.has(index)) return;
        if (!root) {
          if (!saved.has(index)) saved.set(index, memoryFile());
          handles.set(index, saved.get(index));
          return;
        }
        if (!entry) {
          // File System Standard §2.4.2 and §2.6.5 give a visible directory entry and a
          // content flush, without a crash guarantee for the name: it is looked up before use.
          await directory.getFileHandle(fixed(index), {create: true});
          entry = await directory.getFileHandle(fixed(index));
          files.info.made++;
        }
        try { handles.set(index, await entry.createSyncAccessHandle()); }
        catch (error) {
          // WebKit reports contention as InvalidStateError on a bucket file.
          if (error.name === 'InvalidStateError') refuse('Busy');
          throw error;
        }
      },
      release() {
        for (const [index, handle] of handles) if (index !== 0) handle.close();
        handles.get(0)?.close();
        handles.clear();
      },
      // The allowance in the store's bytes: what the origin has left and what the fixed
      // files hold, less one unit for each pool file. The browser charges a pool file's
      // unit and the store does not count it, so no hand-out can meet the quota. An open's
      // figure is worked out when the module asks, from the lengths it `first` read.
      first: [],
      async refresh(estimate = root && storage.estimate?.(), first) {
        const {quota, usage} = await estimate || {};
        if (!handles.size || !Number.isSafeInteger(quota) || !Number.isSafeInteger(usage)) return;
        const figure = files.figure = () => {
          files.figure = undefined;
          let held = -unit * (handles.size - 2);
          for (const [index, handle] of handles) held += first?.[index] ?? handle.getSize();
          files.info.allowance = BigInt(Math.max(0, quota - usage + held));
        };
        if (!first) figure();
      },
      // `ready` settles to the module's count of pool files: an existing slot 0 is leased meanwhile.
      async load(ready) {
        let found = saved, early = [], pool;
        if (root) {
          // The listing and the storage reads begin while the lease is being taken: they touch
          // no file, and no other handle is asked for until the lease is held.
          early = [namesOf(directory, ready), storage.persisted?.(), storage.estimate?.()];
          for (const read of early) read?.catch(() => {});
          const lease = await existing(() => directory.getFileHandle('0'));
          // A directory with names and no slot 0 has lost it, and is not made whole again.
          if (!lease && (found = await early[0]).size && !found.has(0)) refuse('CannotRecover', {reason: 'manifest file 0 is missing'});
          await files.acquire(0, lease ?? (await ready, found.get(0)));
          pool = await ready;
          // Names are made and never removed: an early listing with every name, or with none
          // beside a slot 0 still empty, holds under the lease. Another is read again.
          found = await early[0];
          if (found.size ? found.size < 2 + pool : handles.get(0).getSize()) found = await namesOf(directory, pool);
          // A slot that is missing beside a slot with bytes may have held the newer manifest.
          // Opening from the other would drop every commit made since, so the open is refused.
          // Slot 1 is made before any pool file, so only a directory that is new lacks it.
          if (!found.has(1)) {
            if (found.size > 1 || handles.get(0).getSize() !== 0) refuse('CannotRecover', {reason: 'manifest file 1 is missing'});
            await files.acquire(1);
          }
        }
        // A pool file's name that is missing is made again, empty (INTERFACE.md, "A lost name").
        // The handles open together. Every one is settled before a failure is reported, so
        // the release that follows closes each that opened.
        pool ??= await ready;
        const opened = await Promise.allSettled(Array.from({length: 2 + pool}, (_, index) => files.acquire(index, root && found.get(index))));
        const failed = opened.find(result => result.status === 'rejected');
        if (failed) throw failed.reason;
        if (!root) return;
        const [persisted] = await Promise.all([early[1], files.refresh(early[2], files.first)]);
        files.info.persisted = persisted ?? null;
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
    len: file => BigInt(call(file, (handle, size = handle.getSize()) => (files().first[file >>> 0] ??= size, size))),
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
    allowance: () => (files().figure?.(), files().info.allowance ?? -1n),
  };
}
