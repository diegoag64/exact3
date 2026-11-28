import assert from 'node:assert/strict';
import { test } from 'bun:test';
import { readFile } from 'node:fs/promises';
import { refusalTable } from '../../../web/build.mjs';
import { decodeRefusal } from '../../../web/refusal.mjs';

const table = refusalTable(await readFile('game/core/src/present/scopes.rs', 'utf8'), 5);
const sentence = 'look row `Colour` key `undeclared` is unavailable or undeclared; add it to `looks: [Colour => KEYS]` and bake its `looks of Colour` text';
// Each module where the fixture's build left it (`build.mjs --native`), by the build's own name.
async function acceptance(name) {
  const bytes = await readFile(`game/target/look-rows-build/${name}.wasm`);
  const { instance } = await WebAssembly.instantiate(bytes);
  const wasm = instance.exports, session = wasm.session_new(1, 1n);
  assert(session);
  const input = wasm.allocate(session, 8);
  new DataView(wasm.memory.buffer).setBigUint64(input, 1n, true);
  assert.equal(wasm.make(session), 0);
  assert.throws(() => wasm.attach(session, 0, 64, 48, 1), WebAssembly.RuntimeError);
  assert(wasm.panicked(session));
  assert.equal(wasm.output_len(session), 0, 'a poisoned session publishes no partial frame');
  const receipt = new Uint8Array(wasm.memory.buffer, wasm.panic_message(), wasm.panic_len());
  assert.equal(receipt[0], 0, 'the real panic hook retains the typed payload');
  assert.equal(new TextDecoder().decode(receipt.slice(1, 6)), 'E0751');
  assert.equal(decodeRefusal(receipt, table), sentence);
  const other = (await WebAssembly.instantiate(bytes)).instance.exports;
  assert(!other.panicked(other.session_new(1, 2n)), 'another instance remains usable');
}
test('a development Wasm read preserves E0751 and its sentence through the host', () => acceptance('look-receipt'), 60000);
test('a stable delivery preserves E0751 and its sentence through the host', () => acceptance('look-receipt-stable'), 60000);
test('a nightly delivery preserves E0751 and its sentence through the host', () => acceptance('look-receipt-nightly'), 60000);
test('dropping the real panic payload is refused', () => assert.rejects(acceptance('look-receipt-seed'), /typed payload/), 60000);
