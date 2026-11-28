import { assertBunVersion } from '../../web/bun-pin.mjs';
assertBunVersion();
// A constant 24-slot effect with no history pays for neither a compiler nor a ring.
import assert from 'node:assert/strict';
import { readFile, writeFile, mkdir } from 'node:fs/promises';
import { resolve } from 'node:path';
import { brotliCompressSync } from 'node:zlib';
import { optimizeWasm, sourcePathFlags } from '../../web/build.mjs';
import { execFileSync } from 'node:child_process';
import { ledger, stripNames } from '../../web/build-ledger.mjs';
import { cargoArtifact } from '../../scripts/artifact.mjs';

const pathFlags = sourcePathFlags(execFileSync('rustc', ['--print', 'sysroot'], { encoding: 'utf8' }).trim());
const dir = resolve('game/target/particle-bytes');
function noRuntimeTableOrRing(reading) {
  const functions = reading.functions.filter(f =>
    /exact_game_fx::effect::compile|exact_game_fx::effect::Table>::build|exact_game_fx::effect::Compiled>::payload|exact_game_fx::history::Ring>::|exact_game_render_core::producer::Changes>::restart/.test(f.name));
  assert.deepEqual(functions, [], 'constant effects retain runtime compilation, effect packing or ring history');
}
function noFileReadiness(reading) {
  assert(!reading.functions.some(f => f.name.includes('arrival::Waits>::scopes')), 'constant atlas frames retain a wait accessor');
  assert(!reading.functions.some(f => /arrival::sync_pending|arrival::Shelves/.test(f.name)), 'constant atlas frames retain file readiness');
}
function borrowedWaits(reading) {
  const accessors = reading.functions.filter(f => f.name.includes('arrival::Waits>::scopes'));
  assert(accessors.length > 0, 'file-picture fixture retains no wait accessor');
  assert(accessors.every(f => f.bytes <= 12), 'wait inspection walk retained; borrow the scope index');
  console.log(JSON.stringify({ waitAccessors: accessors }));
}
assert.throws(() => noRuntimeTableOrRing({ functions: [{ name: '<exact_game_render_core::producer::Changes>::restart' }] }), /constant effects retain/);
assert.throws(() => borrowedWaits({ functions: [] }), /retains no wait accessor/);
assert.throws(() => noFileReadiness({ functions: [{ name: '<Shelves as exact_game_render_core::arrival::Waits>::scopes', bytes: 4 }] }), /retain a wait accessor/);
assert.throws(() => noFileReadiness({ functions: [{ name: 'exact_game_render_core::arrival::sync_pending' }] }), /constant atlas frames retain file readiness/);
function ceiling(value, maximum, label, unit = 'raw') {
  assert(value <= maximum, `${label} is ${value} ${unit} bytes; ceiling ${maximum}`);
}
function kind(cost, maximum, label) {
  ceiling(cost.raw, maximum.raw, label);
  ceiling(cost.brotli, maximum.brotli + maximum.allowance, label, 'compressed');
  console.log(JSON.stringify({ kind: label, ...cost, ceiling: maximum }));
}
// Brotli allows measured checkout-path variation because remapped builds can reorder equal-length code and source-location data.
const ceilings = {
  small: { raw: 38_449, brotli: 12_745, allowance: 294 },
  regions: { raw: 41_337, brotli: 13_627, allowance: 317 },
  report: { raw: 24_916, brotli: 9_253, allowance: 236 },
};
const regionExtraCeiling = 1_200, regionExtraAllowance = 23;
for (const [label, maximum] of Object.entries(ceilings)) {
  assert.throws(() => kind({ ...maximum, raw: maximum.raw + 1 }, maximum, label), /raw bytes; ceiling/);
  assert.throws(() => kind({ ...maximum, brotli: maximum.brotli + maximum.allowance + 1 }, maximum, label), /compressed bytes; ceiling/);
  console.log(`PASS ${label} raw one-byte excess and compressed excess beyond allowance refused`);
}
assert.throws(() => ceiling(regionExtraCeiling + regionExtraAllowance + 1, regionExtraCeiling + regionExtraAllowance, 'region overhead', 'compressed'), /compressed bytes; ceiling/);
const difference = (a, b) => ({ raw: a.raw - b.raw, brotli: a.brotli - b.brotli });
if (process.argv.includes('--read')) {
  noRuntimeTableOrRing(JSON.parse(await readFile(process.argv[process.argv.indexOf('--read') + 1], 'utf8')));
} else {
  await mkdir(dir, { recursive: true });
  async function build(name, cfg) {
    const module = await cargoArtifact(['build', '--release', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-2d', '--example', 'particles_wasm', '--target', 'wasm32-unknown-unknown'], { name: 'particles_wasm', kind: 'example', extension: 'wasm' }, {
      env: { CARGO_BUILD_JOBS: '4', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0', CARGO_ENCODED_RUSTFLAGS: [...pathFlags, '--cfg', 'exact_particles_small', ...cfg.split(' ').filter(Boolean)].join('\x1f') },
    });
    const bytes = await optimizeWasm(module, false);
    const reading = ledger(bytes), shipped = stripNames(bytes);
    await writeFile(`${dir}/${name}-ledger.json`, JSON.stringify(reading));
    await writeFile(`${dir}/${name}.wasm`, bytes);
    const result = { name, raw: shipped.length, brotli: brotliCompressSync(shipped).length, reading };
    console.log(JSON.stringify({ ...result, reading: reading.rows }));
    return result;
  }
  const installed = await build('installed', '');
  noRuntimeTableOrRing(installed.reading);
  noFileReadiness(installed.reading);
  const reports = reading => reading.functions.filter(f => f.name.includes('exact_game_fx::particle::Particles'));
  const noReport = reading => assert.deepEqual(reports(reading), [], 'unused particle report retained');
  noReport(installed.reading);
  assert(!Buffer.from(await readFile(`${dir}/installed.wasm`)).includes(Buffer.from('fx_word(record.word0, 35u)')), 'cell-only table retained region shader');
  const absent = await build('absent', '--cfg exact_particles_unused');
  const cost = difference(installed, absent);
  // Typed frame selection keeps region resolution and the CPU report outside this installation.
  console.log(JSON.stringify({ addedByConstantKind: cost }));
  const regions = await build('regions', '--cfg exact_particles_regions');
  noRuntimeTableOrRing(regions.reading);
  noFileReadiness(regions.reading);
  assert(Buffer.from(await readFile(`${dir}/regions.wasm`)).includes(Buffer.from('fx_word(record.word0, 35u)')), 'framed table omitted region shader');
  const report = await build('report', '--cfg exact_particles_report');
  assert.throws(() => noReport(report.reading), /unused particle report retained/);
  const { instance } = await WebAssembly.instantiate(await readFile(`${dir}/report.wasm`), {});
  assert.equal(instance.exports.particle_report_count(), 24);
  console.log(JSON.stringify({ regionKind: regions.brotli - absent.brotli, noReport: installed.brotli, report: report.brotli, reportCost: report.brotli - installed.brotli }));
  kind(cost, ceilings.small, 'small');
  kind(difference(regions, absent), ceilings.regions, 'regions');
  kind(difference(report, installed), ceilings.report, 'report');
  const overhead = difference(regions, installed);
  ceiling(overhead.brotli, regionExtraCeiling + regionExtraAllowance, 'region overhead', 'compressed');
  console.log(JSON.stringify({ regionOverhead: overhead, ceiling: regionExtraCeiling, allowance: regionExtraAllowance }));
  for (const seed of ['runtime', 'ring']) {
    const mutant = await build(seed, `--cfg exact_particles_${seed}`);
    assert.throws(() => noRuntimeTableOrRing(mutant.reading), /constant effects retain/);
    console.log(`PASS ${seed} production seed refused`);
  }
  const fileCfg = '--cfg exact_particles_arrival';
  const files = await build('files', fileCfg);
  borrowedWaits(files.reading);
  const arrival = await WebAssembly.instantiate(await readFile(`${dir}/files.wasm`), {});
  assert(arrival.instance.exports.particle_arrivals() > 0, 'file-picture fixture exercises a shelf wait and its arrival');
  const path = 'game/render-core/src/arrival.rs', original = await readFile(path, 'utf8');
  const walk = `self.scopes
            .values()
            .flatten()
            .filter(|w| w.owner == owner)
            .map(|w| w.scope)
            .collect()`;
  let mutant = original;
  for (const [from, to] of [
    ['fn scopes(&self) -> &KeyMap<ScopeKey, Vec<Waiting>>;', 'fn scopes(&self, owner: u32) -> Vec<Scope>;'],
    ['fn scopes(&self) -> &KeyMap<ScopeKey, Vec<Waiting>> {\n        &self.scopes\n    }', `fn scopes(&self, owner: u32) -> Vec<Scope> {\n        ${walk}\n    }`],
    [`w.scopes()
                .values()
                .flatten()
                .filter(|w| w.owner == producer)
                .map(|w| w.scope)
                .collect()`, 'w.scopes(producer)'],
  ]) {
    assert.equal(mutant.split(from).length, 2, 'allocating wait seed must replace exactly one source site');
    mutant = mutant.replace(from, to);
  }
  try {
    await writeFile(path, mutant);
    const allocating = await build('allocating-wait', fileCfg);
    assert.throws(() => borrowedWaits(allocating.reading), /wait inspection walk retained/);
    console.log('PASS allocating virtual wait traversal refused on the file-picture delivery');
  } finally {
    await writeFile(path, original);
  }
}
