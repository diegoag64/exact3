import { replySchema } from '../reply-schema.mjs';

// Reply batches use LE integers, u64 byte lengths, u8 option tags and a trailing FNV-1a.
// Magic, version, record fields and variant tags come from the generated Rust descriptor.
export function decodeReplies(input) {
  const bytes = input instanceof Uint8Array ? input : new Uint8Array(input);
  if (bytes.length < 24) throw Error('reply truncated; fix: transfer the complete reply batch');
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength), end = bytes.length - 8;
  let hash = 0xcbf29ce484222325n;
  for (let i = 0; i < end; i++) hash = BigInt.asUintN(64, (hash ^ BigInt(bytes[i])) * 0x100000001b3n);
  if (view.getBigUint64(end, true) !== hash) throw Error('reply checksum; fix: transfer the complete reply batch');
  let at = 0;
  const take = n => { if (!Number.isSafeInteger(n) || n < 0 || n > end - at) throw Error('reply length; fix: send a complete field'); const p = at; at += n; return p; };
  const u8 = () => view.getUint8(take(1)), u32 = () => view.getUint32(take(4), true), u64 = () => view.getBigUint64(take(8), true);
  const blob = () => { const n = Number(u64()); return bytes.subarray(take(n), at); };
  const string = () => new TextDecoder('utf-8', { fatal: true }).decode(blob());
  const option = f => { const present = u8(); if (present > 1) throw Error('reply option tag'); return present ? f() : null; };
  if (String.fromCharCode(...bytes.subarray(take(4), at)) !== replySchema.magic || u32() !== replySchema.version) throw Error('reply version; fix: regenerate bindings');
  const count = Number(u64()), out = [];
  if (!Number.isSafeInteger(count) || count > (end - at) / 16) throw Error('reply count exceeds input');
  const fields = entries => Object.fromEntries(entries.map(([key, type]) => [key, read(type)]));
  const read = type => {
    if (type === 'u8') return u8();
    if (type === 'u32') return u32();
    if (type === 'u64') return u64();
    if (type === 'string') return string();
    if (type.option) return option(() => read(type.option));
    if (type.vec === 'u8') return blob();
    if (type.record) return fields(type.record);
    if (type.variants) {
      const tag = u32(), row = type.variants.find(row => row[0] === tag);
      if (!row) throw Error('reply variant tag; fix: regenerate bindings');
      return { tag, name: row[1], ...fields(row[2]) };
    }
    throw Error('unsupported reply field; fix: extend the reader for this primitive');
  };
  for (let i = 0; i < count; i++) out.push(read(replySchema.record));
  if (at !== end) throw Error('reply trailing bytes');
  return out;
}
