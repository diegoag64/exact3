import {fileImports, fileSystem, refusal, refuse} from './file-layer.mjs';

const absent = 0xffffffffffffffffn;
const kinds = [null, 'KeyOutOfBounds', 'ReservedKey', 'BatchOutOfBounds', 'Superseded', 'Busy',
  'Full', 'HostFailure', 'NotAByteStore', 'UnsupportedFormat', 'CannotRecover'];
function uint(value, max = absent) {
  if (typeof value !== 'bigint' || value < 0n || value > max) throw TypeError('expected an unsigned store integer');
  return value;
}
export function serve(scope, makeFiles = fileSystem, imports = fileImports) {
  const directory = makeFiles(scope);
  let files, wasm, handle, rows, remaining, preparation, dirty = false, pressure = 0n;
  const view = (ptr, count) => new Uint8Array(wasm.memory.buffer, ptr >>> 0, count >>> 0);
  const words = (ptr, count) => new Uint32Array(wasm.memory.buffer, ptr >>> 0, count);
  const fields = () => new BigUint64Array(wasm.memory.buffer, wasm.details(handle) >>> 0, 3);
  const host = {
    ...imports(() => files, view, words),
    visit(key, keyLen, value, valueLen) {
      const answer = value ? view(value, valueLen).slice() : null;
      rows.push(keyLen ? [view(key, keyLen).slice(), answer] : answer);
      return --remaining > 0 ? 1 : 0;
    },
  };
  async function start() {
    const reply = await fetch(new URL('./store.wasm', import.meta.url));
    if (!reply.ok) throw Error(`could not load byte store module (${reply.status})`);
    const {instance} = await WebAssembly.instantiateStreaming(reply, {host});
    wasm = instance.exports;
    handle = wasm.session_new();
  }
  function check(code, opening = false) {
    if (!code) return;
    const [first, second, repair] = fields();
    const kind = kinds[code];
    const detail = opening ? {duringRepair: repair !== 0n} : {};
    switch (kind) {
      case 'KeyOutOfBounds': detail.bytes = Number(first); break;
      case 'Superseded': Object.assign(detail, {requested: first, recorded: second}); break;
      case 'UnsupportedFormat': detail.version = Number(first); break;
      case 'HostFailure':
      case 'CannotRecover': detail.reason = new TextDecoder().decode(view(Number(first), Number(second))); break;
    }
    refuse(kind, detail);
  }
  function requests(which) {
    const descriptor = BigInt.asUintN(64, wasm[which](handle));
    return words(Number(descriptor & 0xffffffffn), Number(descriptor >> 32n));
  }
  function release() {
    if (handle) wasm.session_drop(handle);
    handle = 0;
    wasm = undefined;
    files?.release();
    files = undefined;
    dirty = false;
    pressure = 0n;
  }
  async function removeFinished() {
    for (const number of requests('finished')) await files.remove(number);
  }
  async function prepare() {
    if (!dirty) return;
    await removeFinished();
    for (const number of requests('needed')) await files.acquire(number);
    dirty = false;
  }
  async function follow(action) {
    try { await action(); }
    catch (error) { preparation = refusal(error); }
  }
  async function open({name, epoch, options}, destroy) {
    if (files) refuse('Busy', destroy ? {} : {duringRepair: false});
    try {
      if (typeof name !== 'string' || !name.length || name === '.' || name === '..' || /[/\\\0]/.test(name)) {
        throw TypeError('use one directory component for the store name');
      }
      if (!destroy) uint(epoch);
      await start();
      if (options !== undefined) {
        const {sliceBytes, rewriteFloor, rewriteRatio, backpressureBytes} = options;
        if (!Number.isInteger(sliceBytes) || sliceBytes < 0 || sliceBytes > 0xffffffff) {
          throw TypeError('sliceBytes must be a u32');
        }
        check(wasm.options(handle, sliceBytes, uint(rewriteFloor), uint(rewriteRatio), uint(backpressureBytes)));
      }
      files = await directory(name, !destroy);
      if (!files) {
        release();
        return null;
      }
      await files.load();
      if (destroy) {
        check(wasm.destroy(handle));
        await follow(removeFinished);
        release();
        return null;
      }
      check(wasm.bootstrap(handle), true);
      const first = fields()[0];
      if (first !== absent) await files.acquire(Number(first));
      check(wasm.open(handle, epoch), true);
      dirty = true;
      await follow(prepare);
      return files.info;
    } catch (error) {
      release();
      const detail = refusal(error);
      if (!destroy) detail.duringRepair ??= false;
      throw detail;
    }
  }

  function packet(bytes) {
    if (!(bytes instanceof Uint8Array)) throw TypeError('expected store request bytes');
    const ptr = wasm.input(handle, bytes.byteLength);
    if (!ptr) refuse('Full');
    view(ptr, bytes.byteLength).set(bytes);
  }

  async function dispatch(message) {
    const {op, bytes, reverse, strict, stopAfter} = message;
    if (op === 'open' || op === 'destroy') return open(message, op === 'destroy');
    if (!files) refuse('HostFailure', {reason: 'open the byte store first'});
    switch (op) {
      case 'get_many': {
        packet(bytes);
        check(wasm.get_many(handle));
        const [ptr, count] = fields(), length = Number(count);
        const entries = new DataView(wasm.memory.buffer, Number(ptr), length * 8);
        try {
          return Array.from({length}, (_, i) => {
            const value = entries.getUint32(i * 8, true), size = entries.getUint32(i * 8 + 4, true);
            return size === 0xffffffff ? null : view(value, size).slice();
          });
        } finally { wasm.input(handle, 0); }
      }
      case 'get':
      case 'range': {
        if (op === 'range' && (typeof reverse !== 'boolean' ||
          (stopAfter !== undefined && !(Number.isSafeInteger(stopAfter) && stopAfter >= 1)))) {
          throw TypeError('range needs a direction and a positive stopAfter when supplied');
        }
        packet(bytes);
        rows = [];
        remaining = stopAfter ?? Infinity;
        try {
          check(wasm[op](handle, Number(reverse)));
          return op === 'get' ? rows[0] : rows;
        } finally { rows = undefined; }
      }
      case 'commit': {
        if (typeof strict !== 'boolean') throw TypeError('commit needs a durability');
        await prepare();
        packet(bytes);
        const status = wasm.commit(handle, Number(strict));
        if (status) {
          dirty = true;
          check(status);
        }
        check(wasm.backpressure_count(handle));
        const count = fields()[0];
        dirty = count !== pressure;
        pressure = count;
        if (dirty) await follow(prepare);
        return null;
      }
      case 'maintain': {
        await prepare();
        const status = wasm.maintain(handle);
        check(status);
        const more = fields()[0] !== 0n;
        dirty = true;
        await follow(prepare);
        return more;
      }
      case 'space': {
        check(wasm.space(handle));
        const [disk, reclaimable, allowance] = fields();
        return {disk, reclaimable, allowance: allowance === absent ? null : allowance};
      }
      case 'needed':
      case 'finished': return Array.from(requests(op));
      case 'backpressure_count':
        check(wasm.backpressure_count(handle));
        return fields()[0];
      case 'close':
        check(wasm.close(handle));
        release();
        return null;
      default: throw TypeError('unknown byte store operation');
    }
  }

  function transfers(value) {
    if (value instanceof Uint8Array) return [value.buffer];
    if (Array.isArray(value)) return value.flatMap(transfers);
    return [];
  }

  let queue = Promise.resolve();
  scope.onmessage = ({data}) => {
    const id = data?.id;
    queue = queue.then(async () => {
      try {
        const value = await dispatch(data);
        scope.postMessage({id, ok: true, value, ...(preparation && {preparation})}, transfers(value));
      } catch (error) {
        scope.postMessage({id, ok: false, refusal: refusal(error)});
      } finally { preparation = undefined; }
    });
  };
}
