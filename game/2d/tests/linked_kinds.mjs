// Run after the page's wasm build; inspect data and named functions before stripping.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { execFileSync } from 'node:child_process';
import { homedir } from 'node:os';
import { resolve } from 'node:path';
import { inspectWasm } from '../../../gpu/ring/tests/wasm-bytes.mjs';

const seeded = process.argv.includes('--seed');
const path = 'game/web/target/wasm32-unknown-unknown/release/exact_game_web_fixture.wasm';
if (seeded) {
  const sysroot = execFileSync('rustc', ['--print', 'sysroot'], { encoding: 'utf8' }).trim();
  const flags = [[homedir(), '/home'], [resolve('.'), '/src'], [sysroot, '/rust/sysroot']].map(([a,b]) => `--remap-path-prefix=${a}=${b}`);
  flags.push('--cfg=exact_2d_seed_shape');
  execFileSync('cargo', ['build', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-web-fixture', '--target', 'wasm32-unknown-unknown', '--release', '--locked'], {
    stdio: 'inherit', env: { ...process.env, CARGO_BUILD_JOBS: '4', CARGO_TARGET_DIR: resolve('game/web/target'), CARGO_PROFILE_RELEASE_STRIP: 'debuginfo', CARGO_PROFILE_RELEASE_OPT_LEVEL: 'z', CARGO_ENCODED_RUSTFLAGS: flags.join('\x1f') },
  });
}
const bytes = await readFile(path);
const functions = inspectWasm(bytes).functions;
assert(functions.some(f => !f.name.startsWith('unnamed:')), 'build with function names retained');
const markers = [
  ['shape shader', Buffer.from('fn sdf_box')],
  ['shape geometry', Buffer.from('E0205')],
  ['digit bitmap', Buffer.from([14,17,19,21,25,17,14,4,12,4,4,4,4,14])],
  ['number formatter', Buffer.from('integer seconds')],
  ['digit shader', Buffer.from('var digit_atlas:')],
];
const failures = markers.filter(([, marker]) => bytes.includes(marker)).map(([name]) => name);
for (const symbol of ['shape_geometry', 'sync_shape', 'font_atlas_rgba', 'format_number', 'sync_numbers']) {
  if (functions.some(f => f.name.includes(symbol))) failures.push(`symbol ${symbol}`);
}
const check = () => assert.deepEqual(failures, [], 'sprite-only wasm links optional kind code');
if (seeded) {
  assert.throws(check, /sprite-only wasm links optional kind code/);
  assert(failures.includes('shape shader') && failures.includes('shape geometry'), 'base producer seed links the shape implementation');
  console.log(`PASS seeded linked-kinds refused: ${failures.join(', ')}`);
} else {
  check();
  console.log('PASS linked-kinds: shape, bitmap, formatter data and symbols absent');
}
