// Runs Cairn's rollback and save table on wasm32 and holds it to the native pins.
// bun game/fixtures/cairn/tests/hashes-wasm.mjs <cairn_hashes_wasm.wasm>
import { assertBunVersion } from '../../../web/bun-pin.mjs';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';

assertBunVersion();
const pinned = (await readFile(new URL('./rollback.rs', import.meta.url), 'utf8'))
  .match(/PINNED: \[u64; 16\] = \[([^\]]*)\]/)[1].match(/0x[0-9a-f]{16}/g);
assert.equal(pinned.length, 16, 'sixteen pinned hashes');
const { instance } = await WebAssembly.instantiate(await Bun.file(process.argv[2]).arrayBuffer());
const at = instance.exports.cairn_hashes();
const words = new BigUint64Array(instance.exports.memory.buffer, at, 16);
const found = [...words].map(w => '0x' + w.toString(16).padStart(16, '0'));
console.log(found.join('\n'));
assert.deepEqual(found, pinned, 'wasm32 agrees with the native pins');
console.log('wasm32 agrees with the sixteen native pins');
