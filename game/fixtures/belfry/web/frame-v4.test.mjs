import { test, expect } from 'bun:test';
import { readFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { versionFour } from './frame-v4.mjs';
import { decodeFrame, encodeFrame } from '../../../../gpu/ring/tests/frame-codec.mjs';

const first = path => {
  const bytes = Buffer.from(readFileSync(new URL(path, import.meta.url), 'utf8').replace(/\s/g, ''), 'hex');
  return bytes.subarray(0, bytes.indexOf(bytes.subarray(0, 8), 8));
};
const current = first('../../../render-core/tests/post_baseline.hex');
const previous = first('../../../../gpu/ring/tests/frame-v4.hex');
const digest = bytes => createHash('sha256').update(bytes).digest('hex');
const accepts = bytes => expect(digest(versionFour(bytes))).toBe(digest(previous));

test('projection preserves the previous commands and repairs the checksum', () => {
  accepts(current);
  expect(Buffer.from(versionFour(current))).toEqual(previous);
});
for (const field of ['bias_constant', 'bias_slope']) test(`a nonzero ${field} is refused`, () => {
  const frame = decodeFrame(current, true);
  const depth = frame.commands.find(c => c.name === 'CreateRenderPipeline' && c.desc.depth).desc.depth;
  depth[field] = 1;
  expect(() => versionFour(encodeFrame(frame))).toThrow('version four has no depth bias');
});
test('a changed command is refused by the previous pin', () => {
  const frame = decodeFrame(current, true);
  frame.commands.find(c => c.name === 'Draw').vertices.end++;
  expect(() => accepts(encodeFrame(frame))).toThrow();
});
test('a corrupt recording is refused before projection', () => {
  const corrupt = Buffer.from(current);
  corrupt[corrupt.length - 1] ^= 1;
  expect(() => versionFour(corrupt)).toThrow('checksum');
});
