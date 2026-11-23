import { decodeReplies as decode } from './page.mjs';
import { replySchema } from './reply-schema.mjs';
// Test assertions use a flat view of the generated record; the production reader returns its schema.
export const decodeReplies = bytes => decode(bytes).map(({ submission: id, generation, body: b }) => ({
  ...b, ...b.refusal, id, generation, tag: b.tag, command: b.command_index ?? b.refusal?.command_index ?? null,
  readback: b.id, pipeline: b.handle?.index, pipelineGeneration: b.handle?.generation,
  lostGeneration: b.generation, format: b.format?.tag,
}));
const assert = (ok, reason) => { if (!ok) throw Error(reason); };
export function checkCorpus(bytes) {
  const replies = decode(bytes), out = [];
  const number = (v, n) => { for (let i = 0; i < n; i++) out.push(Number((BigInt(v) >> BigInt(8 * i)) & 255n)); };
  const fields = (value, entries) => { for (const [key, type] of entries) write(value[key], type); };
  const write = (value, type) => {
    if (type === 'u8') number(value, 1);
    else if (type === 'u32') number(value, 4);
    else if (type === 'u64') number(value, 8);
    else if (type === 'string') write(new TextEncoder().encode(value), { vec: 'u8' });
    else if (type.vec === 'u8') { number(value.length, 8); out.push(...value); }
    else if (type.option) { number(value === null ? 0 : 1, 1); if (value !== null) write(value, type.option); }
    else if (type.record) fields(value, type.record);
    else if (type.variants) { const row = type.variants.find(row => row[0] === value.tag); assert(row[1] === value.name, 'variant name'); number(value.tag, 4); fields(value, row[2]); }
    else throw Error('uncovered primitive');
  };
  out.push(...new TextEncoder().encode(replySchema.magic)); number(replySchema.version, 4); number(replies.length, 8);
  for (const r of replies) write(r, replySchema.record);
  let hash = 0xcbf29ce484222325n;
  for (const byte of out) hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * 0x100000001b3n);
  number(hash, 8);
  assert(out.length === bytes.length && out.every((v, i) => v === bytes[i]), 'every generated field reencodes identically');
  const refuses = bad => { try { decode(bad); return false; } catch { return true; } };
  for (let end = 0; end < bytes.length; end++) assert(refuses(bytes.subarray(0, end)), 'truncation accepted');
  for (let i = 0; i < bytes.length; i++) { const bad = bytes.slice(); bad[i] ^= 1; assert(refuses(bad), 'corruption accepted'); }
  // Each variant's tag is validated even when the batch checksum is repaired.
  const bad = bytes.slice(); bad.fill(255, 28, 32); hash = 0xcbf29ce484222325n;
  for (const byte of bad.subarray(0, -8)) hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * 0x100000001b3n);
  new DataView(bad.buffer).setBigUint64(bad.length - 8, hash, true); assert(refuses(bad), 'unknown tag accepted');
  return replies.length;
}
