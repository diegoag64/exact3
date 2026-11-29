import '../../web/bun-pin.mjs';
// Hourly acceptance: real native deliveries and source mutations through the same input doors.
import assert from 'node:assert/strict';
import { readFile, writeFile, mkdtemp, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
const env = { ...process.env, CARGO_BUILD_JOBS: '4', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0' };
const delivery = { ...env, RUSTFLAGS: '', CARGO_ENCODED_RUSTFLAGS: '' };
const optimized = { ...delivery, CARGO_ENCODED_RUSTFLAGS: '--cfg=exact_game_development' };
async function run(args, environment = env) {
  const child = Bun.spawn(args, { env: environment, stdout: 'pipe', stderr: 'pipe' });
  const [out, err, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  return { out, err, code };
}
const cargo = ['cargo', 'test', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-core'];
async function law(name, environment) {
  return run([...cargo, ...(name === 'development_delivery' ? ['--release'] : []), '--test', name, ...(name === 'development_delivery' ? ['--', '--include-ignored'] : [])], environment);
}
for (const [name, environment] of [['development', env], ['development_delivery', delivery]]) {
  const answer = await law(name, environment);
  assert.equal(answer.code, 0, answer.err + answer.out);
}
const { cargoArtifact } = await import('../../scripts/artifact.mjs');
const schema = await run(['cargo', 'run', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-plant-life', '--example', 'schema', '--quiet']);
assert.equal(schema.code, 0, schema.err);
const markers = JSON.parse(schema.out.match(/^export const developmentCommands = (.+);$/m)[1]);
async function native(environment, mode, scan = false) {
  const artifact = await cargoArtifact(['build', '--release', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-plant-life', '--example', 'delivery_probe'], { name: 'delivery_probe', kind: 'example', executable: true }, { env: environment });
  const answer = await run([artifact, mode, markers[0] + 'exact_game_plant_life::development_commands::Development'], environment);
  if (scan && answer.code === 0) {
    const scanned = await run([process.execPath, 'game/web/development-scan.mjs', artifact, ...markers]);
    assert.equal(scanned.code, 0, scanned.err);
    console.log(scanned.out.trim());
  }
  return answer;
}
for (const [environment, mode] of [[delivery, 'delivery'], [optimized, 'development']]) {
  const answer = await native(environment, mode, mode === 'delivery');
  assert.equal(answer.code, 0, answer.err + answer.out);
  console.log(answer.out.trim());
}
const policy = 'game/core/src/development.rs', original = await readFile(policy, 'utf8');
try {
  const broken = original.replace('!cfg!(any(debug_assertions, exact_game_development))', 'false');
  assert.notEqual(broken, original);
  await writeFile(policy, broken);
  const answer = await native(delivery, 'delivery');
  assert(answer.code !== 0 && answer.err.includes('assertion failed'), answer.err);
  console.log('plain release admitting a command: refused');
} finally { await writeFile(policy, original); }
const seeds = [
  ['restored input log', 'game/core/src/checkpoints.rs', 'if trace.active && checkpoint.state.recording != trace.generation {', 'if false {', 'development', env],
  ['send refusal', 'game/core/src/sim.rs', 'self.input(InputEvent { at, player, kind })', 'self.input(InputEvent { at, player, kind }).expect("message"); Ok(())', 'development', env],
  ['input refusal', 'game/core/src/sim.rs', 'if crate::development::DELIVERY {', 'if false {', 'development_delivery', delivery],
  ['save refusal', 'game/core/src/input.rs', 'if crate::development::DELIVERY && self.development_pending() {', 'if false {', 'development_delivery', delivery],
  ['recording refusal', 'game/core/src/sim.rs', 'if trace.active && trace.capsule {', 'if false {', 'development', env],
  ['tick reader', 'game/core/src/development.rs', 'm.topic.strip_prefix(PREFIX) == Some(T::NAME)', 'false', 'development', env],
  ['recording start', 'game/core/src/input_recording.rs', 'if self.input.pending.development_pending() {', 'if false {', 'development', env],
];
for (const [name, file, from, to, test, environment] of seeds) {
  const source = await readFile(file, 'utf8'), broken = source.replace(from, to);
  assert.notEqual(source, broken, `${name}: source mutation applied`);
  try {
    await writeFile(file, broken);
    const answer = await law(test, environment);
    assert(answer.code !== 0 && answer.out.includes('test result: FAILED'), `${name}: acceptance must refuse a runnable mutation\n${answer.err}\n${answer.out}`);
    console.log(`${name}: refused`);
  } finally { await writeFile(file, source); }
}
const dir = await mkdtemp(join(tmpdir(), 'development-reader-'));
try {
  const probe = join(dir, 'reader.rs');
  await writeFile(probe, 'pub fn read<T: exact_game_core::data::DevelopmentCommands>(input: &exact_game_core::Input) { let _ = input.development::<T>(); }');
  for (const [name, environment, allowed] of [['development', env, true], ['delivery', delivery, false]]) {
    const built = await run(['cargo', 'build', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-core', ...(allowed ? [] : ['--release']), '--message-format=json'], environment);
    assert.equal(built.code, 0, built.err);
    const artifact = built.out.trim().split('\n').map(s => JSON.parse(s)).find(a => a.reason === 'compiler-artifact' && a.target.name === 'exact_game_core');
    const lib = artifact.filenames.find(p => p.endsWith('.rlib'));
    const answer = await run(['rustc', '--edition=2021', '--crate-type=lib', probe, '--extern', `exact_game_core=${lib}`, '-L', `dependency=${join(lib, '..', 'deps')}`, '-o', join(dir, `${name}.rlib`)], environment);
    if (allowed) assert.equal(answer.code, 0, answer.err);
    else assert(answer.code !== 0 && answer.err.includes('no method named `development`'), answer.err);
    console.log(`${name} reader: ${allowed ? 'compiled' : 'refused'}`);
  }
} finally { await rm(dir, { recursive: true, force: true }); }
