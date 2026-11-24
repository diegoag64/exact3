import assert from 'node:assert/strict';
import { readdir, readFile } from 'node:fs/promises';
import { test } from 'bun:test';
import { DESCRIPTIVE, assertNothingDescriptive } from '../build.mjs';

// Lantern Field's page wasm with its names, from the toolchain its last build used.
async function named() {
  const { toolchain } = JSON.parse(await readFile('game/fixtures/lantern-field/web/dist/bytes.json', 'utf8'));
  const target = toolchain.name === 'stable' ? 'game/web/target' : `game/target/web-${toolchain.name}`;
  return readFile(`${target}/wasm32-unknown-unknown/release/exact_game_lantern_field.wasm`);
}

// Lantern Field's native `schema` example, which links the export (`--description`) and no scanner.
async function schema() {
  const dir = 'game/target/debug/examples';
  for (const file of (await readdir(dir)).filter(f => /^schema-[0-9a-f]+$/.test(f)).sort()) {
    const bytes = await readFile(`${dir}/${file}`);
    if (bytes.includes(Buffer.from('exact_game_lantern_field'))) return bytes;
  }
  throw Error(`no Lantern Field schema example in ${dir}; fix: bun game/web/build.mjs --game lantern-field --check`);
}

test('a delivery wasm holds nothing of the authoring description, and a binary that links the export is refused naming all four', async () => {
  assertNothingDescriptive(await named());
  const native = await schema();
  // Seed: the native example, which links the export, scanned as a delivery.
  assert.throws(() => assertNothingDescriptive(native), new RegExp(`holds the authoring description: ${DESCRIPTIVE.map(s => s.replace(/\./g, '\\.')).join(', ')}; fix: `));
});
