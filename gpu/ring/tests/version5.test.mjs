import { test, expect } from 'bun:test';
import { readFileSync } from 'node:fs';
import { frameSchema } from '../frame-schema.mjs';
import { encodeWire } from '../ring.mjs';
import { decodeFrame } from './frame-codec.mjs';
const hex = path => Buffer.from(readFileSync(new URL(path, import.meta.url), 'utf8').replace(/\s/g, ''), 'hex');
const frames = bytes => {
  const next = bytes.indexOf(bytes.subarray(0, 8), 8);
  return [bytes.subarray(0, next), bytes.subarray(next)];
};
const old = hex('./frame-v4.hex');
const current = hex('../../../game/render-core/tests/post_baseline.hex');
const record = JSON.parse(JSON.stringify(frameSchema.record), (key, value) => key === 'record' ? value.filter(([name]) => !['bias_constant', 'bias_slope'].includes(name)) : value);
test('version five normalizes every kept frame to its previous bytes', () => {
  expect(frameSchema.version).toBe(5);
  const normalized = frames(current).map(bytes => {
    const frame = decodeFrame(bytes, true);
    for (const c of frame.commands) if (c.name === 'CreateRenderPipeline' && c.desc.depth) {
      expect([c.desc.depth.bias_constant, c.desc.depth.bias_slope]).toEqual([0, 0]);
    }
    return encodeWire(frame, { ...frameSchema, version: 4 }, record);
  });
  expect(Buffer.concat(normalized)).toEqual(old);
});
test('version four is refused before reading its changed depth payload', () => {
  for (const bytes of frames(old)) expect(() => decodeFrame(bytes, true)).toThrow('wire version');
});
