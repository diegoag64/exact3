import { assertBunVersion } from '../../web/bun-pin.mjs';
assertBunVersion();
// Native acceptance and wasm must give the same hostile codes and valid records.
import assert from 'node:assert/strict';

const env = { ...process.env, CARGO_BUILD_JOBS: '4', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0' };
async function run(args, more = {}) {
  const child = Bun.spawn(args, { env: { ...env, ...more }, stdout: 'pipe', stderr: 'pipe' });
  const [out, error, code] = await Promise.all([
    new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited,
  ]);
  assert.equal(code, 0, `${args.join(' ')}\n${out}\n${error}`);
  return out;
}
const native = await run(['cargo', 'test', '--manifest-path', 'game/Cargo.toml',
  '-p', 'exact-game-asset', '--test', 'model', '-p', 'exact-game-asset-bake', '--test', 'gltf', '-p', 'exact-game-3d', '--test', 'model_setup', '--', '--nocapture']);
await run(['cargo', 'build', '--release', '--manifest-path', 'game/Cargo.toml',
  '-p', 'exact-game-asset', '--example', 'asset_refusals_wasm',
  '-p', 'exact-game-asset-bake', '--example', 'asset_bake_wasm', '-p', 'exact-game-3d', '--example', 'model_setup_wasm', '--target', 'wasm32-unknown-unknown'],
  { CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS: 'true' });
for (const [example, entry, prefix] of [
  ['asset_refusals_wasm', 'model_verdicts', 'model-reader-verdicts'],
  ['asset_bake_wasm', 'model_outputs', 'model-verdicts'],
  ['model_setup_wasm', 'model_setup_verdicts', 'model-setup-verdicts'],
]) {
  const expected = native.match(new RegExp(`${prefix}=([0-9a-f]+)`))?.[1];
  assert(expected, `native acceptance did not print ${prefix}`);
  const { instance } = await WebAssembly.instantiate(await Bun.file(
    `game/target/wasm32-unknown-unknown/release/examples/${example}.wasm`).arrayBuffer(), {});
  const actual = BigInt.asUintN(64, instance.exports[entry]()).toString(16).padStart(16, '0');
  assert.equal(actual, expected, `${entry}: wasm differs from native acceptance`);
  console.log(`${entry}: ${actual} PASS`);
}
