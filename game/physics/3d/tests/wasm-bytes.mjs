import { assertBunVersion } from '../../../web/bun-pin.mjs';
assertBunVersion();
// Run from the repository root with the wasm32 target installed.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { brotliCompressSync } from 'node:zlib';
import { assertNoOrderedMap, ledger, stripNames } from '../../../web/build-ledger.mjs';
import { inspectWasm } from '../../../../gpu/ring/tests/wasm-bytes.mjs';

const explain = process.argv.includes('--ledger');
// Seed: each exercised module with an added exported symbol of 8 KiB that
// Brotli cannot shrink must exceed its byte bar.
const seeded = process.argv.includes('--seeded-symbol');
const target = resolve(process.env.CARGO_TARGET_DIR ?? 'game/target', 'wasm32-unknown-unknown/release');
const env = { ...process.env, CARGO_PROFILE_RELEASE_LTO: 'fat', CARGO_PROFILE_RELEASE_OPT_LEVEL: 'z',
  CARGO_PROFILE_RELEASE_STRIP: 'debuginfo' };
const args = ['--manifest-path', 'game/Cargo.toml', '--release', '--target', 'wasm32-unknown-unknown'];
const dims = ['2d', '3d'].map(d => 'exact-game-physics-' + d);
const budgets = new Map([[dims[0], 122219], [dims[1], 154741]]);

// The signed removal costs include their compression interactions. The
// remaining swept code reconciles those costs to the measured exception.
function checkSweepCosts(design) {
  const header = '| Exercised sweep bytes | 2D | 3D |';
  assert(design.includes(header), 'missing D5 sweep byte accounting');
  const table = design.split(header)[1].split('\n\n')[0];
  const rows = [...table.matchAll(/^\| ([^|]+) \| (-?\d+) \| (-?\d+) \|$/gm)];
  const [reference, ...parts] = rows;
  const measured = parts.pop();
  const growth = parts.pop();
  assert.equal(reference[1], 'Reference delta over core');
  assert.equal(parts.at(-1)[1], 'Other swept code and compression interactions');
  assert.equal(growth[1], 'Total growth');
  assert.equal(measured[1], 'Measured delta over core');
  for (const [i, name] of dims.entries()) {
    const bytes = row => Number(row[i + 2]);
    assert.equal(parts.reduce((sum, row) => sum + bytes(row), 0), bytes(growth), name + ' signed costs');
    assert.equal(bytes(reference) + bytes(growth), bytes(measured), name + ' measured growth');
    assert.equal(Math.ceil(bytes(measured) * 105 / 100), budgets.get(name), name + ' five-percent bar');
  }
}
const design = new URL('../../../../llp/1188-cow-paged-deterministic-rigid-body-physics.rfc.md', import.meta.url);
checkSweepCosts(readFileSync(design, 'utf8'));
const build = (cmd, ...more) => execFileSync('cargo', [cmd, ...args, ...more], { env, stdio: 'inherit' });
const example = (name) => readFileSync(resolve(target, 'examples', name + '.wasm'));
const artifacts = [];
build('build', '-p', 'exact-game-core', '--example', 'physics_baseline');
artifacts.push(['core', example('physics_baseline')]);
build('build', '-p', dims[0], '-p', dims[1], '--lib');
// Hold the application source, crate identity and core inputs fixed. Supply the
// same two --extern arguments Cargo passes to an app declaring both libraries.
const libraries = dims.flatMap(pkg => {
  const name = pkg.replaceAll('-', '_');
  return ['--extern', name + '=' + resolve(target, 'lib' + name + '.rlib')];
});
build('rustc', '-p', 'exact-game-core', '--example', 'physics_baseline', '--', ...libraries);
artifacts.push(['unused', example('physics_baseline')]);
const examples = ['physics_planar', 'physics_spatial'];
for (const [i, name] of examples.entries()) {
  build('build', '-p', dims[i], '--example', name);
  artifacts.push([dims[i], example(name)]);
}
build('build', '-p', 'exact-game-physics-core', '--example', 'physics_collision_baseline');
artifacts.push(['collision', example('physics_collision_baseline')]);
for (const [i, name] of examples.entries()) {
  build('rustc', '-p', dims[i], '--example', name, '--', '--cfg', 'physics_collision_fixture');
  artifacts.push([dims[i] + '+collision', example(name)]);
}
for (const [i, name] of examples.entries()) {
  build('rustc', '-p', dims[i], '--example', name, '--', '--cfg', 'physics_surface_fixture');
  artifacts.push([dims[i] + '+authoring', example(name)]);
  build('rustc', '-p', dims[i], '--example', name, '--', '--cfg', 'physics_surface_fixture', '--cfg', 'physics_query_fixture');
  artifacts.push([dims[i] + '+queries', example(name)]);
}
build('rustc', '-p', dims[1], '--example', 'physics_spatial', '--', '--cfg', 'physics_prism_fixture');
artifacts.push([dims[1] + '+prism', example('physics_spatial')]);
build('rustc', '-p', dims[1], '--example', 'physics_spatial', '--', '--cfg', 'physics_point_hull_fixture');
artifacts.push([dims[1] + '+point-hull', example('physics_spatial')]);
assert.deepEqual(stripNames(artifacts[0][1]), stripNames(artifacts[1][1]));
assert.throws(() => assertNoOrderedMap([{ name: 'alloc::collections::btree::map' }]));
// The exercised modules' Brotli bars over the core fixture (LLP 1188 D5): the
// measured bytes plus five percent.
function enforceByteBar(name, compressed, baseline) {
  const delta = compressed - baseline;
  const budget = budgets.get(name);
  if (budget !== undefined && delta > budget) {
    throw new Error(`${name} exceeds its Brotli budget: ${delta} > ${budget}`);
  }
}

if (seeded) {
  const base = brotliCompressSync(stripNames(artifacts[0][1])).length;
  for (const [i, name] of examples.entries()) {
    build('rustc', '-p', dims[i], '--example', name, '--', '--cfg', 'physics_added_symbol');
    const bytes = brotliCompressSync(stripNames(example(name))).length;
    assert.throws(() => enforceByteBar(dims[i], bytes, base),
      { message: `${dims[i]} exceeds its Brotli budget: ${bytes - base} > ${budgets.get(dims[i])}` });
    console.log(`${dims[i]} with added symbol refused at ${bytes - base} B`);
  }
}

async function run(stripped, entry = 'run') {
  const { instance } = await WebAssembly.instantiate(stripped);
  const hash = instance.exports[entry](3);
  assert.equal(typeof hash, 'bigint', 'run must return an i64 state digest');
  return hash.toString();
}

// A valid module with the same entry point that traps when executed.
const trap = Uint8Array.from([
  0, 97, 115, 109, 1, 0, 0, 0,
  1, 6, 1, 96, 1, 127, 1, 126,
  3, 2, 1, 0,
  7, 7, 1, 3, 114, 117, 110, 0, 0,
  10, 5, 1, 3, 0, 0, 11,
]);
await assert.rejects(() => run(trap), WebAssembly.RuntimeError);

const checked = await Promise.allSettled(artifacts.map(async ([name, named]) => {
  const accounting = inspectWasm(named);
  const input = accounting.functions.map(f => f.name).join('\n') + '\n';
  const names = execFileSync('c++filt', ['-i'], { input, encoding: 'utf8', maxBuffer: 32 << 20 }).trim().split('\n');
  assert(names.some(n => n.includes('exact_game_core::')), 'expected demangled core symbols');
  assert(!names.some(n => /::flt2dec::|core::fmt::float::/.test(n)), `${name} links float formatting`);
  const { functions, rows } = ledger(named, accounting, names);
  assertNoOrderedMap(functions);
  // Every query path by its module or its function name, wherever it is linked.
  const queryPath = /exact_game_physics_(?:2d|3d)::.*(?:query_api::|query_shapes::|>?::query_(?:read|parts|core|triangles|leaves)\b)|exact_game_physics_core::query::/;
  const querySymbols = functions.filter(f => queryPath.test(f.name)).length;
  if (name.endsWith('+queries')) {
    assert(querySymbols > 0, name + ' exercises the rigid query code');
  } else {
    assert.equal(querySymbols, 0, name + ' links query code without selecting it');
  }
  const stripped = stripNames(named);
  const hash = name === 'collision' ? undefined : await run(stripped);
  const collisionHash = name.includes('collision') ? await run(stripped, 'collision_query') : undefined;
  const surfaceHash = /\+(authoring|queries)$/.test(name) ? await run(stripped, 'run_surface') : undefined;
  const code = accounting.sections['10'];
  const data = accounting.sections['11'];
  const definitionBytes = Object.fromEntries(Object.entries(rows)
    .sort((a, b) => b[1] - a[1]).slice(0, 10));
  const largest = functions.sort((a, b) => b.bytes - a.bytes).slice(0, 6);
  return { name, stripped: stripped.length, brotli: brotliCompressSync(stripped).length,
    ...(explain ? {
      sections: { code, data, other: stripped.length - code - data },
      definitionBytes, largest,
    } : {}),
    orderedMapSymbols: 0, querySymbols, hash, collisionHash, surfaceHash };
}));
const failures = checked.flatMap((result, i) => result.status === 'rejected'
  ? [new Error(artifacts[i][0], { cause: result.reason })] : []);
if (failures.length) throw new AggregateError(failures, 'Wasm shipment checks failed');

const baseline = checked[0].value.brotli;
const collision = checked.find(({ value }) => value.name === 'collision').value;
for (const { value } of checked) {
  const delta = value.brotli - baseline;
  const budget = budgets.get(value.name);
  const collisionDelta = value.name.endsWith('+collision') ? value.brotli - collision.brotli : undefined;
  if (collisionDelta !== undefined) {
    assert.equal(value.collisionHash, collision.collisionHash, 'the linked collider query must agree');
    const physicsName = value.name.slice(0, -'+collision'.length);
    const original = checked.find(({ value }) => value.name === physicsName).value;
    assert.equal(value.hash, original.hash, 'the collision control must preserve the exercised tick');
  }
  console.log(JSON.stringify({ ...value, delta, collisionDelta, budget,
    withinBudget: budget === undefined ? undefined : delta <= budget }));
}
for (const { value } of checked) {
  enforceByteBar(value.name, value.brotli, baseline);
}
