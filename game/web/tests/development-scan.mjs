import '../bun-pin.mjs';
// Hourly delivery seed: a command spelling in emitted page text reaches the artifact scan.
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
const file = 'game/fixtures/plant-life/web/index.html', source = await readFile(file, 'utf8');
const broken = source.replace('</title>', ' DevFill</title>');
assert.notEqual(source, broken);
try {
  await writeFile(file, broken);
  const child = Bun.spawn([process.execPath, 'game/fixtures/plant-life/build.mjs'], { stdout: 'pipe', stderr: 'pipe', env: { ...process.env, CARGO_BUILD_JOBS: '4', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0' } });
  const [out, err, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  assert(code !== 0 && (out + err).includes('holds development command text DevFill') && (out + err).includes('rename the development command'), out + err);
  console.log('emitted page text DevFill: delivery refused with spelling and rename fix');
} finally { await writeFile(file, source); }
