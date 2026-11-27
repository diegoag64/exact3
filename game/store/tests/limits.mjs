import { assertBunVersion } from '../../web/bun-pin.mjs';
assertBunVersion();
// Run the same public-interface limit checks as native tests, on wasm32.
// --seeds restores each source file after an out-of-band mutation and requires
// the same exported acceptance check to trap. Seeds use development builds only.
import { readFileSync, writeFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import assert from 'node:assert/strict';

const root = resolve(import.meta.dir, '../../..');
const release = process.argv.includes('--release');
const seeds = process.argv.includes('--seeds');
assert(!(release && seeds), 'seeds are development-only');
const wasm = resolve(root, `game/target/wasm32-unknown-unknown/${release ? 'release' : 'debug'}/examples/limits.wasm`);
function build() {
  const result = spawnSync('cargo', ['build', '--manifest-path', 'game/Cargo.toml', '-p',
    'exact-game-store', '--example', 'limits', '--target', 'wasm32-unknown-unknown',
    ...(release ? ['--release'] : [])], {
    cwd: root, stdio: 'inherit', env: { ...process.env, CARGO_BUILD_JOBS: '4',
      CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0' },
  });
  assert.equal(result.status, 0, 'the limit fixture builds');
}
async function run(name) {
  const { instance } = await WebAssembly.instantiate(readFileSync(wasm), {});
  instance.exports[name]();
}
build();
for (const name of ['hash_limit', 'staging_limit', 'generation_limit',
  ...(release ? [] : ['retirement_cost'])]) {
  await run(name);
  console.log(`PASS wasm32 ${name}`);
}
if (seeds) {
  const cases = [
    ['column.rs', 'hash_limit', [
      ['(0u64, 0u64)', '(0u64, 0usize)'],
      ['bytes += scratch.as_bytes().len() as u64;', 'bytes += scratch.as_bytes().len();'],
      ['add(Count::BytesHashed, bytes);', 'add(Count::BytesHashed, bytes as u64);'],
    ]],
    ['lib.rs', 'generation_limit', [
      ['generation.saturating_add(1)', 'generation.wrapping_add(1)'],
    ]],
    ['staged.rs', 'staging_limit', [
      ['let mut batch = Vec::new();', 'let mut batch = Vec::with_capacity(n as usize);'],
    ]],
    ['lib.rs', 'retirement_cost', [
      ['            self.first_free(self.lowest)',
        '            self.first_free(self.lowest);\n            self.first_free(self.lowest)'],
    ]],
  ];
  for (const [file, name, edits] of cases) {
    const path = resolve(root, 'game/store/src', file);
    const original = readFileSync(path, 'utf8');
    try {
      let changed = original;
      for (const [before, after] of edits) {
        assert.equal(changed.split(before).length, 2, `one seed site: ${before}`);
        changed = changed.replace(before, after);
      }
      writeFileSync(path, changed);
      build();
      await assert.rejects(run(name), WebAssembly.RuntimeError);
      console.log(`PASS refused seed ${name}`);
    } finally {
      writeFileSync(path, original);
    }
  }
  build();
}
