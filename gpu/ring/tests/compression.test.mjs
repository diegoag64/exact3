import { assertBunVersion } from '../../../game/web/bun-pin.mjs';
assertBunVersion();
import assert from 'node:assert/strict';
import { mkdtemp, rm, access, readFile, writeFile, mkdir } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
if (process.argv.includes('--seeds')) {
  const p = Bun.spawn([process.execPath, import.meta.path, '--seed'], {stdout: 'pipe', stderr: 'pipe'});
  const [out, err, code] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text(), p.exited]);
  assert.equal(code, 1, 'required-directory seed must fail'); assert.match(err, /compressor census without optional directory.*ENOENT/s);
  console.log(JSON.stringify({seed: 'required-compressor-directory', status: 'REFUSED', reason: 'compressor census without optional directory: ENOENT'})); process.exit(0);
}
let script = new URL('compression.mjs', import.meta.url);
if (process.argv.includes('--seed')) {
  const source = await readFile(script, 'utf8'), from = ".catch(error=>{if(error.code==='ENOENT')return [];throw error;})";
  assert(source.includes(from)); script = new URL('../dist/compression-seed.mjs', import.meta.url);
  await mkdir(new URL('../dist', import.meta.url), {recursive: true}); await writeFile(script, source.replace(from, ''));
}
const directory = await mkdtemp(join(tmpdir(), 'ring-compressor-'));
try {
  await assert.rejects(access(join(directory, '.bun', 'bin')), {code: 'ENOENT'});
  const program = `import { compression } from ${JSON.stringify(script.href)}; console.log(JSON.stringify(await compression(${JSON.stringify(join(directory, '.bun', 'bin'))})));`;
  const p = Bun.spawn([process.execPath, '--eval', program], {stdout: 'pipe', stderr: 'pipe'});
  const [out, err, code] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text(), p.exited]);
  assert.equal(code, 0, `compressor census without optional directory: ${err}`);
  const result = JSON.parse(out);
  assert.equal(result.readings.length, 1, 'only the running Bun is required');
  assert.equal(result.readings[0].version, Bun.version, 'running Bun is counted');
  console.log(JSON.stringify({name: 'compression', status: 'PASS', version: Bun.version, optionalDirectory: 'absent'}));
} finally { await rm(directory, {recursive: true, force: true}); }
