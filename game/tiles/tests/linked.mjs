// Inspect the delivery's named functions before stripping.
import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {inspectWasm} from '../../../gpu/ring/tests/wasm-bytes.mjs';
const seeded = process.argv.includes('--seed');
const paths = process.argv.slice(2).filter(arg => arg !== '--seed');
assert(paths.length > 0, 'pass at least one built wasm');
for (const path of paths) {
  const bytes = await readFile(path);
  const functions = inspectWasm(bytes).functions;
  assert(functions.some(f => !f.name.startsWith('unnamed:')), 'retain function names for this check');
  const linked = functions.filter(f => f.name.includes('exact_game_tiles')).map(f => f.name);
  const check = () => assert.equal(linked.length, 0, 'unused tiles code is linked');
  if (seeded) {
    assert.throws(check, /unused tiles code is linked/);
    console.log('PASS linked tiles seed refused');
  } else {
    check();
    console.log(`PASS no tiles linked: ${path}`);
  }
}
