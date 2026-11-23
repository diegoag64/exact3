import assert from 'node:assert/strict';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { board, epoch, location, seeds, station, typed } from './calls.mjs';
import { out, tool } from './module.mjs';
import { decode, encode, plain } from './value.mjs';

export const calls = {
  ...seeds, typed, picked: station('sj'), tick: board('mv', 'north', epoch + 1000),
  late: board('mv', 'south', epoch + 14 * 60 * 60 * 1000),
};

export function oracle() {
  const input = out + 'inputs/';
  const expected = out + 'expected/';
  mkdirSync(input, { recursive: true });
  const files = Object.entries(calls).map(([name, value]) => {
    const path = input + name;
    writeFileSync(path, encode(value));
    return path;
  });
  tool('native', 'native', expected, ...files);
  const bytes = Object.fromEntries(Object.keys(calls).map(name => [name, readFileSync(expected + name)]));
  const values = Object.fromEntries(Object.entries(bytes).map(([name, reply]) => [name, plain(decode(reply))]));
  for (const [name, reply] of Object.entries(bytes)) {
    assert.deepEqual(Buffer.from(encode(decode(reply))), reply, name + ' codec bytes');
  }
  assert.deepEqual(values.location, plain(location));
  assert.deepEqual(values.station, ['mv', 'Mountain View', 4, 0]);
  assert.ok(values.north.length > 0 && values.south.length > 0);
  assert.ok(values.late.length * 8 <= values.south.length);
  return { values, bytes, input, expected };
}
