import { assertBunVersion } from '../../web/bun-pin.mjs';
assertBunVersion();
import assert from 'node:assert/strict';
import { copyFile, mkdir, readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { build, NIGHTLY, NIGHTLY_CARGO, NIGHTLY_RUSTC } from '../../web/build.mjs';

const root = 'game/fixtures/look-rows', target = resolve('game/target/look-rows-build');
await mkdir(target, { recursive: true });
const description = `${target}/description`, rows = `${target}/rows.rs`, part = `${target}/looks`;
const { RUSTUP_TOOLCHAIN: _, ...env } = process.env;
const run = async (args, extra = {}) => {
  const child = Bun.spawn(['cargo', ...args], { env: { ...env, ...extra, CARGO_BUILD_JOBS: '4', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0' }, stdout: 'inherit', stderr: 'inherit' });
  assert.equal(await child.exited, 0, args.join(' '));
};
const manifest = ['--manifest-path', 'game/Cargo.toml'];
/** Builds one example and gives the path of its module, as Cargo's own messages name it. */
const module = async (args, extra) => {
  const child = Bun.spawn(['cargo', ...args, '--message-format', 'json'], { env: { ...env, ...extra, CARGO_BUILD_JOBS: '4', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0' }, stdout: 'pipe', stderr: 'inherit' });
  const [out, code] = await Promise.all([new Response(child.stdout).text(), child.exited]);
  assert.equal(code, 0, args.join(' '));
  const made = out.split('\n').filter(line => line.startsWith('{')).map(line => JSON.parse(line))
    .filter(m => m.reason === 'compiler-artifact' && m.target.kind.includes('example')).flatMap(m => m.filenames).filter(f => f.endsWith('.wasm'));
  assert.equal(made.length, 1, `one module from ${args.join(' ')}, found ${made.length}`);
  return made[0];
};
await run(['run', ...manifest, '-p', 'exact-game-look-rows-fixture', '--example', 'description', '--', description]);
await run(['run', ...manifest, '-p', 'exact-game-scene-text', '--bin', 'scene-check', '--', description, `${root}/content`, '--looks', part, '--look-package', 'exact-game-look-rows-fixture', '--look-rust', rows]);
await run(['test', ...manifest, '-p', 'exact-game-look-rows-fixture', '--test', 'baked', '--', '--ignored', '--nocapture'], { EXACT_LOOK_ROWS_EXACT_GAME_LOOK_ROWS_FIXTURE: rows, EXACT_LOOK_DESCRIPTION_EXACT_GAME_LOOK_ROWS_FIXTURE: (await readFile(description)).readBigUInt64LE((await readFile(description)).length - 8).toString(), EXACT_LOOK_PART: part });
if (process.argv.includes('--native')) {
  const bytes = await readFile(description), digest = bytes.readBigUInt64LE(bytes.length - 8).toString();
  for (const [name, release, nightly, flags] of [
    ['look-receipt', false, false, []],
    ['look-receipt-seed', false, false, ['--cfg=web_seed_drop_payload']],
    ['look-receipt-stable', true, false, []],
    ['look-receipt-nightly', true, true, NIGHTLY_RUSTC],
  ]) {
    // The module is copied to a name of the fixture's own from the path Cargo reports: a test that
    // spelled the build directory's layout would read a stale file after a layout change.
    const built = await module(['build', ...manifest, '-p', 'exact-game-look-rows-fixture', '--example', 'undeclared', '--target', 'wasm32-unknown-unknown', ...(release ? ['--release'] : []), ...(nightly ? NIGHTLY_CARGO : [])], {
      CARGO_TARGET_DIR: resolve('game/target', name),
      CARGO_ENCODED_RUSTFLAGS: flags.join('\x1f'),
      ...(nightly ? { RUSTUP_TOOLCHAIN: NIGHTLY } : {}),
      EXACT_LOOK_ROWS_EXACT_GAME_LOOK_ROWS_FIXTURE: rows,
      EXACT_LOOK_DESCRIPTION_EXACT_GAME_LOOK_ROWS_FIXTURE: digest,
    });
    await copyFile(built, `${target}/${name}.wasm`);
  }
}
if (process.argv.includes('--window')) {
  const release = process.argv.includes('--release'), report = `${target}/window-${release ? 'release' : 'development'}.json`;
  await run(['run', ...manifest, ...(release ? ['--release'] : []), '-p', 'exact-game-look-rows-fixture', '--example', 'window', '--', '--held', '--window', '--report', report, '--screenshot', `${report}.png`], { EXACT_LOOK_ROWS_EXACT_GAME_LOOK_ROWS_FIXTURE: rows, EXACT_LOOK_DESCRIPTION_EXACT_GAME_LOOK_ROWS_FIXTURE: (await readFile(description)).readBigUInt64LE((await readFile(description)).length - 8).toString() });
  const drawn = JSON.parse(await readFile(report, 'utf8'));
  assert.equal(drawn.tick, 0);
  assert.equal(drawn.records.length, 6);
  assert(drawn.records.every(r => JSON.stringify(r.rgba) === '[80,180,240,255]'));
  assert(drawn.colours.some(c => JSON.stringify(c.rgba) === '[80,180,240,255]' && c.drawn > 0));
} else if (!process.argv.includes('--native')) await build(['--game', process.env.EXACT_LOOK_FIXTURE_PLAIN === '1' ? 'look-literals' : 'look-rows', ...process.argv.slice(2)]);
