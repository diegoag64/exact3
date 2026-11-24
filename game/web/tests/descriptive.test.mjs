import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readdir, readFile } from 'node:fs/promises';
import { test } from 'bun:test';
import { assertNothingDescriptive } from '../build.mjs';
import { inspectWasm } from '../../../gpu/ring/tests/wasm-bytes.mjs';

const demangle = names => execFileSync('c++filt', { input: names.join('\n') + '\n', encoding: 'utf8' }).trim().split('\n');
const wasmNames = wasm => demangle(inspectWasm(wasm).functions.map(f => f.name));

// Lantern Field's page wasm, from the toolchain its last build used.
async function page() {
  const { toolchain } = JSON.parse(await readFile('game/fixtures/lantern-field/web/dist/bytes.json', 'utf8'));
  const target = toolchain.name === 'stable' ? 'game/web/target' : `game/target/web-${toolchain.name}`;
  return readFile(`${target}/wasm32-unknown-unknown/release/exact_game_lantern_field.wasm`);
}

// Lantern Field's native `schema` example, which links the export (`--description`): its symbols' paths.
async function schema() {
  const dir = 'game/target/debug/examples';
  for (const file of (await readdir(dir)).filter(f => /^schema-[0-9a-f]+$/.test(f)).sort()) {
    const bytes = await readFile(`${dir}/${file}`);
    if (bytes.includes(Buffer.from('exact_game_lantern_field'))) return demangle(execFileSync('nm', ['-j', `${dir}/${file}`], { encoding: 'utf8' }).trim().split('\n').map(n => n.replace(/^_/, '')));
  }
  throw Error(`no Lantern Field schema example in ${dir}; fix: cargo build --manifest-path game/Cargo.toml -p exact-game-lantern-field --example schema`);
}

// The seed: an optimized wasm that keeps a type's notes as data and holds no function of the description.
// No other step builds it, so the test does when it is missing.
async function seed() {
  const file = 'game/target/wasm32-unknown-unknown/release/examples/described_seed.wasm';
  const build = ['build', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-scene', '--example', 'described_seed', '--release', '--target', 'wasm32-unknown-unknown'];
  await readFile(file).catch(() => execFileSync('cargo', build, { stdio: 'ignore' }));
  return readFile(file);
}

test('a delivery holds nothing of the authoring description, and names that only share a word pass', async () => {
  const wasm = await page();
  assertNothingDescriptive(wasmNames(wasm), wasm);
  // A resolve links a game's listed types and walks its list.
  assertNothingDescriptive(['<exact_game_lantern_field::authored::Authored as exact_game_core::authoring::Authored>::list', '<exact_game_lantern_field::authored::Wall as exact_game_data::Data>::decode', 'game::about::page', 'game::Description::new', 'exact_game_core::authoring::describer::x', '<T as game::Data>::about']);
});

test('seeded: the export and a type\'s notes are each refused, and so is a binary that links the export', async () => {
  const contaminated = ['exact_game_core::authoring::described::<impl exact_game_core::authoring::described::Description>::export', 'exact_game_core::authoring::describe', '<exact_game_lantern_field::authored::Wall as exact_game_data::Data>::about', 'exact_game_data::Data::about'];
  for (const name of contaminated) assert.throws(() => assertNothingDescriptive([name]), /holds the authoring description: .+; fix: /);
  const kept = await seed();
  assertNothingDescriptive(wasmNames(kept));
  assert.throws(() => assertNothingDescriptive(wasmNames(kept), kept), /holds the authoring description: the data of a type's notes for tools \(its marker\); fix: /);
  const native = await schema();
  assert.throws(() => assertNothingDescriptive(native), /holds the authoring description: .*exact_game_core::authoring::describe/);
}, 600_000);
