import '../../../web/bun-pin.mjs';
// Hourly: a native delivery starts with rows baked from its own description profile.
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { cargoArtifact } from '../../../scripts/artifact.mjs';
const file = 'game/fixtures/plant-life/scripts/art';
const env = { ...process.env, CARGO_BUILD_JOBS: '4', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0', RUSTFLAGS: '', CARGO_ENCODED_RUSTFLAGS: '' };
async function run(args, extra = {}) {
  const child = Bun.spawn(args, { env: { ...env, ...extra }, stdout: 'pipe', stderr: 'pipe' });
  const [out, err, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  return { text: out + err, code };
}
async function check(scan = false) {
  const baked = await run(['sh', file, '--release']);
  assert.equal(baked.code, 0, baked.text);
  const root = resolve('game/fixtures/plant-life/target/art'), description = await readFile(`${root}/description`);
  const buildEnv = {
    ...env,
    EXACT_LOOK_ROWS_EXACT_GAME_PLANT_LIFE: `${root}/looks.rs`,
    EXACT_LOOK_DESCRIPTION_EXACT_GAME_PLANT_LIFE: description.readBigUInt64LE(description.length - 8).toString(),
  };
  const artifact = await cargoArtifact(['test', '--release', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-plant-life', '--test', 'build_contract', '--no-run'], { name: 'build_contract', kind: 'test', executable: true }, { env: buildEnv });
  const answer = await run([artifact, '--ignored']);
  if (scan && answer.code === 0) {
    const symbols = await run(['nm', artifact]);
    assert.equal(symbols.code, 0, symbols.text);
    assert(!/check_command_extents|command_value/.test(symbols.text), 'delivery links the command validator');
    assert(!(await readFile(artifact)).includes(Buffer.from('an extent needs a number')), 'delivery links extent validation text');
  }
  return answer;
}
const good = await check(true);
assert.equal(good.code, 0, good.text);
const authoring = 'game/core/src/authoring.rs', original = await readFile(authoring, 'utf8');
try {
  const broken = original.replace('crate::development! { description.check_command_extents()?; }', 'description.check_command_extents()?;');
  assert.notEqual(broken, original);
  await writeFile(authoring, broken);
  await assert.rejects(check(true), /delivery links/);
  console.log('native delivery validator symbols: absent; unconditional validation seed: refused');
} finally { await writeFile(authoring, original); }
const source = await readFile(file, 'utf8'), broken = source.replace('build_profile=${1:-}', 'build_profile=');
assert.notEqual(broken, source);
try {
  await writeFile(file, broken);
  const failed = await check();
  assert(failed.code !== 0 && failed.text.includes('the_real_build_starts_from_its_finalized_bake ... FAILED'), failed.text);
  console.log('native release bake: starts; development-profile bake seed: refused');
} finally { await writeFile(file, source); }
