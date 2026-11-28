import { assertBunVersion } from '../../web/bun-pin.mjs';
assertBunVersion();
import assert from 'node:assert/strict';
import { mkdir, writeFile } from 'node:fs/promises';
import { execFileSync } from 'node:child_process';
import { brotliCompressSync } from 'node:zlib';
import { optimizeWasm, sourcePathFlags } from '../../web/build.mjs';
import { ledger, stripNames } from '../../web/build-ledger.mjs';
import { cargoArtifact } from '../../scripts/artifact.mjs';
const dir = 'game/target/picture-wait-bytes';
await mkdir(dir, { recursive: true });
const flags = sourcePathFlags(execFileSync('rustc', ['--print', 'sysroot'], { encoding: 'utf8' }).trim());
const waiting = reading => reading.functions.filter(f => /late::Pending|arrival::sync_pending|arrival::Shelves/.test(f.name));
const absent = reading => assert.equal(waiting(reading).length, 0, 'ready pictures retain sprite waiting');
for (const producer of ['2d', 'tiles']) for (const wait of [false, true]) {
  const path = await cargoArtifact(['build', '--release', '--manifest-path', 'game/Cargo.toml', '-p', `exact-game-${producer}`, '--example', 'picture_wait_wasm', '--target', 'wasm32-unknown-unknown'], { name: 'picture_wait_wasm', kind: 'example', extension: 'wasm' }, {
    env: { CARGO_BUILD_JOBS: '4', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0', CARGO_ENCODED_RUSTFLAGS: [...flags, ...(wait ? ['--cfg', 'exact_picture_wait'] : [])].join('\x1f') },
  });
  const bytes = await optimizeWasm(path, false), reading = ledger(bytes), shipped = stripNames(bytes);
  await writeFile(`${dir}/${producer}-${wait ? 'waiting' : 'ready'}-ledger.json`, JSON.stringify(reading));
  if (wait) {
    assert(waiting(reading).length > 0, 'waiting fixture omitted its capability');
    assert.throws(() => absent(reading), /ready pictures retain sprite waiting/);
  } else absent(reading);
  const { instance } = await WebAssembly.instantiate(bytes, {});
  assert.equal(instance.exports.picture_arrived(), 1);
  console.log(JSON.stringify({ producer, wait, raw: shipped.length, brotli: brotliCompressSync(shipped).length, waiting: waiting(reading) }));
}
