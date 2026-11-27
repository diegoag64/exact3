import { assertBunVersion } from '../../../web/bun-pin.mjs';
assertBunVersion();
import assert from 'node:assert/strict';
import { mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { loadavg } from 'node:os';
const { selectGame } = await import('../../../web/pages.mjs');

const output = resolve(process.argv[2] ?? 'game/trials/compare/browser/dist/profiles');
await mkdir(output, { recursive: true });
const requested = process.argv.length > 3 ? process.argv.slice(3) : ['render-core', 'store', 'core', 'render-core,store', 'render-core,core', 'store,core', 'render-core,store,core'];
const settings = ['', ...requested.filter(Boolean)];
const rows = [];
for (const speed of settings) {
  const name = speed.replaceAll(',', '-').replaceAll(':', '-') || 'size', pages = [], load = [loadavg()[0]];
  const env = { ...process.env, CARGO_BUILD_JOBS: '4', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0', EXACT_GAME_WEB_SPEED: speed };
  for (const game of ['drift', 'lantern-field', 'sounding', 'belfry']) {
    for (const toolchain of ['nightly-2026-08-21', 'stable']) {
      const args = ['--game', game, '--toolchain', toolchain, '--check'];
      const page = await selectGame(args), bytesFile = `${page.dist}/bytes.json`;
      await rm(bytesFile, { force: true });
      const child = Bun.spawn([process.execPath, 'game/web/build.mjs', ...args], { env, stdout: 'pipe', stderr: 'pipe' });
      const [out, err, exit] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
      await writeFile(`${output}/${name}-${game}-${toolchain}.log`, out + err);
      let bytes;
      try { bytes = JSON.parse(await readFile(bytesFile, 'utf8')); } catch {}
      const row = { game, toolchain, exit, brotli: bytes?.total.brotli, ceiling: bytes?.ceiling };
      pages.push(row); console.log(JSON.stringify({ speed, ...row }));
    }
  }
  const timing = `${output}/${name}-timing.json`;
  const args = [process.execPath, 'game/trials/compare/browser/check.mjs', '--cell', '3', '--runs', '5', '--output', timing, '--dist', `${output}/${name}-page`];
  if (speed) args.push('--against', `${output}/size-page`);
  if (speed) args.push('--speed', speed);
  const child = Bun.spawn(args, { env, stdout: 'pipe', stderr: 'pipe' });
  const [out, err, exit] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  await writeFile(`${output}/${name}-timing.log`, out + err); assert.equal(exit, 0, `${name}: browser measurement`);
  load.push(loadavg()[0]);
  rows.push({ speed, load, pages, timing: JSON.parse(await readFile(timing, 'utf8')).table });
  await writeFile(`${output}/profiles.json`, JSON.stringify(rows, null, 2) + '\n');
}
