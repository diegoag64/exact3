import { messages } from './protocol.mjs';

/** Constructs only records declared by the build's boundary table. */
export function record(type, fields) {
  const schema = messages[type], fail = key => { throw Error(`invalid ${type}.${key}; fix: use the declared message fields`); };
  if (!schema) fail('type');
  if (Object.keys(fields).some(key => key !== 'type' && !(key in schema))) fail('extra');
  const out = { type };
  for (const [key, kind] of Object.entries(schema)) {
    const value = fields[key];
    const valid = kind === 'any' ? true : kind === 'integer' ? Number.isSafeInteger(value) && value >= 0
      : kind === 'number' ? Number.isFinite(value)
      : kind === 'canvas' ? value instanceof OffscreenCanvas
      : kind === 'clock' ? ['live', 'held'].includes(value)
      : kind === 'size' ? value && Object.keys(value).sort().join() === 'height,ratio,width' && [value.width, value.height].every(n => Number.isInteger(n) && n >= 1 && n <= 8192) && Number.isFinite(value.ratio) && value.ratio > 0
      : kind === 'bytes' ? Array.isArray(value) && value.every(n => Number.isInteger(n) && n >= 0 && n <= 255)
      : typeof value === kind && value !== null;
    if (!valid) fail(key); out[key] = value;
  }
  return out;
}
