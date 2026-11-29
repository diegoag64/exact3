import '../../web/bun-pin.mjs';
// Hourly: opening an in-memory capsule applies the same rule as decoding its bytes.
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
async function check() {
  const child = Bun.spawn(['cargo', 'test', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-replay', '--lib', 'unmarked_development'], { stdout: 'pipe', stderr: 'pipe', env: { ...process.env, CARGO_BUILD_JOBS: '4', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0' } });
  const [out, err, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  return { out, err, code };
}
const good = await check();
assert.equal(good.code, 0, good.out + good.err);
for (const [name, file, from, to] of [
  ['supplying without validation', 'game/replay/src/rule.rs', 'capsule.validate(&crate::codec::CodecOptions::default())?;', ''],
  ['opening without validation', 'game/replay/src/replay.rs', 'capsule.validate(&crate::codec::CodecOptions::default())?;', ''],
  ['reattaching with a pending command', 'game/replay/src/recorder.rs',
    'pub fn attach(&mut self, sim: &Sim) -> Result<(), Error> {\n        sim.check_capsule_inputs()\n            .map_err(|e| Error(crate::cause::refused(e)))?;',
    'pub fn attach(&mut self, sim: &Sim) -> Result<(), Error> {'],
]) {
  const source = await readFile(file, 'utf8'), broken = source.replace(from, to);
  assert.notEqual(broken, source);
  try {
    await writeFile(file, broken);
    const failed = await check();
    assert(failed.code !== 0 && failed.out.includes('test result: FAILED'), failed.out + failed.err);
    console.log(`${name}: refused`);
  } finally { await writeFile(file, source); }
}
