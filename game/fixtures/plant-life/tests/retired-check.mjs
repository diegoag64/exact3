import '../../../web/bun-pin.mjs';
// Hourly: the old-save acceptance refuses tag reuse, a lost cue and a world mutation.
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
const file = 'game/fixtures/plant-life/src/lib.rs', source = await readFile(file, 'utf8');
async function check() {
  const child = Bun.spawn(['cargo', 'test', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-plant-life', '--test', 'retired'], { stdout: 'pipe', stderr: 'pipe', env: { ...process.env, CARGO_BUILD_JOBS: '4', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0' } });
  const [out, err, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  return { out, err, code };
}
const good = await check();
assert.equal(good.code, 0, good.out + good.err);
const unreadable = 'Err(_) => {\n                    w.cue(NOTE, None, Note::new(What::Unreadable));';
for (const [name, from, to] of [
  ['retired tag reused', '    Away(u64),', '    #[data(tag = 13)]\n    Away(u64),'],
  ['unreadable cue lost', unreadable, 'Err(_) => {'],
  ['unreadable command fills', unreadable, unreadable + '\n                    farm::fill(w, 4);'],
]) {
  const broken = source.replace(from, to);
  assert.notEqual(broken, source, name);
  try {
    await writeFile(file, broken);
    const failed = await check();
    assert(failed.code !== 0 && failed.out.includes('test result: FAILED'), name + failed.out + failed.err);
    console.log(`${name}: refused`);
  } finally { await writeFile(file, source); }
}
