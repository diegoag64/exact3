// The plan Value tags used by Caltrain. The native oracle checks the bytes
// against exact-plan on every call in the fixture.
const toUtf8 = new TextEncoder();
const utf8 = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });
export const record = (...fields) => ({ fields });

export function encode(value) {
  let storage = new Uint8Array(128);
  let view = new DataView(storage.buffer);
  let at = 0;
  function room(length) {
    if (at + length <= storage.length) return;
    const replacement = new Uint8Array(Math.max(at + length, storage.length * 2));
    replacement.set(storage);
    storage = replacement;
    view = new DataView(storage.buffer);
  }
  function count(length) {
    view.setUint32(at, length, true);
    at += 4;
  }
  function write(item) {
    room(9);
    if (typeof item === 'number' && Number.isFinite(item)) {
      storage[at++] = 0;
      view.setFloat64(at, item, true);
      at += 8;
    } else if (typeof item === 'boolean') {
      storage[at++] = 1;
      storage[at++] = +item;
    } else if (typeof item === 'string') {
      const bytes = toUtf8.encode(item);
      storage[at++] = 2;
      count(bytes.length);
      room(bytes.length);
      storage.set(bytes, at);
      at += bytes.length;
    } else {
      const list = Array.isArray(item);
      const children = list ? item : item.fields;
      if (!Array.isArray(children)) throw Error('Unsupported Caltrain value');
      storage[at++] = list ? 6 : 7;
      count(children.length);
      for (const child of children) write(child);
    }
  }
  write(value);
  return storage.slice(0, at);
}

export function decode(bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let at = 0;
  function count() {
    const n = view.getUint32(at, true);
    at += 4;
    if (n > bytes.length - at) throw Error('Value count exceeds payload');
    return n;
  }
  function read(depth) {
    if (depth > 64) throw Error('Value nesting exceeds 64');
    const tag = view.getUint8(at++);
    switch (tag) {
      case 0: {
        const number = view.getFloat64(at, true);
        at += 8;
        if (!Number.isFinite(number)) throw Error('Non-finite value');
        return number;
      }
      case 1: return view.getUint8(at++) !== 0;
      case 2: {
        const n = count();
        const text = utf8.decode(bytes.subarray(at, at + n));
        at += n;
        return text;
      }
      case 6:
      case 7: {
        const n = count();
        const fields = Array.from({ length: n }, () => read(depth + 1));
        return tag === 6 ? fields : { fields };
      }
      default: throw Error('Unexpected Caltrain value tag ' + tag);
    }
  }
  const value = read(0);
  if (at !== bytes.length) throw Error('Trailing value bytes');
  return value;
}

export const plain = value => Array.isArray(value)
  ? value.map(plain)
  : value?.fields ? value.fields.map(plain) : value;
