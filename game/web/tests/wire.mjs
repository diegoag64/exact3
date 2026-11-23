import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { decodeReport, encode } from '../wire.mjs';

function checked(encode) {
  assert.deepEqual([...encode({ at: 8n, player: 0, kind: { name: 'Pressed', 0: 'right' } }, {
    record: [['at', 'U64'], ['player', 'U8'], ['kind', { variants: [[0, 'Pressed', [['0', 'Str']]]] }]],
  })], [8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 5, 0, 0, 0, 114, 105, 103, 104, 116]);
  for (const [value, shape] of [[256, 'U8'], [-1, 'U32'], [1.5, 'I32'], [undefined, 'U8'], [NaN, 'F32'], ['0', 'U64'], [undefined, 'Bool']]) {
    assert.throws(() => encode(value, shape), /fix:/, `refuse ${shape} ${value}`);
  }
}
checked(encode);

const json = new TextEncoder().encode('{"tick":7,"phase":0.1,"pixels":[2,3],"rectangles":[],"colours":[]}');
assert.deepEqual(decodeReport(Uint8Array.of(0, ...json)), {
  tick: 7, phase: 0.1, pixels: [2, 3], rectangles: [], colours: [],
});
const binary = new Uint8Array(1 + 8 + 8 + 4 + 4 + 4);
const view = new DataView(binary.buffer); binary[0] = 1;
view.setUint32(1, 2, true); view.setUint32(5, 3, true); view.setBigUint64(9, 7n, true);
view.setFloat32(17, 0.1, true); view.setUint32(21, 0, true); view.setUint32(25, 0, true);
assert.deepEqual(decodeReport(binary), {
  tick: 7, phase: 0.1, pixels: [2, 3], rectangles: [], colours: [],
});
const seededBinaryOnly = bytes => new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength).getUint32(0, true);
assert.notEqual(seededBinaryOnly(Uint8Array.of(0, ...json)), 2, 'binary-only report seed is refused');
const source = (await readFile('game/web/wire.mjs', 'utf8')).replace('if (!valid)', 'if (false)');
const broken = new Function(source.replace('export function encode', 'return function encode').replace('export function decodeReport', 'function decodeReport'))();
assert.throws(() => checked(broken), /Missing expected exception/, 'unchecked numeric coercion is refused');
console.log('wire: canonical event, both report encodings and retained seeds passed');
