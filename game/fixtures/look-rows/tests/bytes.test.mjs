import assert from 'node:assert/strict';
import { test } from 'bun:test';
import { readFile } from 'node:fs/promises';
import { assertNoDevelopmentLooks } from '../../../web/build.mjs';

// The accepted bar is 896 bytes. With the provider absent from the literal page,
// the complete reader measures 659 on nightly and 799 on stable, including refusal.
const readerBar = 896;
const readerCost = (rows, plain) => assert(rows - plain <= readerBar, `baked reader: ${rows - plain}/${readerBar} compressed bytes`);
test('the baked reader stays within its measured compressed-byte bar', async () => {
  const [rows, plain] = await Promise.all(['dist', 'plain/dist'].map(async dir => JSON.parse(await readFile(`game/fixtures/look-rows/web/${dir}/bytes.json`, 'utf8'))));
  assert.deepEqual(rows.toolchain, plain.toolchain);
  const literal = JSON.parse(await readFile('game/fixtures/look-rows/web/plain/dist/ledger.json', 'utf8'));
  assert(!literal.functions.some(f => /::look_read::/.test(f.name)), 'the literal page carries no look provider or reader');
  readerCost(rows.total.brotli, plain.total.brotli);
});
test('a reader beyond its compressed-byte bar is refused', () => {
  assert.throws(() => readerCost(144404, 142267), /baked reader/);
  assert.throws(() => readerCost(165087, 162764), /baked reader/);
});
test('a delivery carries no field hint metadata or description', async () => {
  const wasm = await readFile('game/fixtures/look-rows/web/dist/fixture.wasm');
  assertNoDevelopmentLooks(wasm);
  assert(!wasm.includes(Buffer.from('exact-described\x7f')));
  const ledger = JSON.parse(await readFile('game/fixtures/look-rows/web/dist/ledger.json', 'utf8'));
  assert(!ledger.functions.some(f => /authoring::describe|::about\b/.test(f.name)));
});

test('a delivery module exporting development installation is refused', () => {
  const module = Buffer.from([0,97,115,109,1,0,0,0,1,4,1,96,0,0,3,2,1,0,7,9,1,5,...Buffer.from('looks'),0,0,10,4,1,2,0,11]);
  assert.throws(() => assertNoDevelopmentLooks(module), /development look installation/);
});
