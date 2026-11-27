import { assertBunVersion } from '../../../game/web/bun-pin.mjs';
assertBunVersion();
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { sizes } from '../build.mjs';
import { sameRuntime, unchangedTree } from './blocks-run.mjs';
const runtime = await sizes();
for (const files of Object.values(runtime)) for (const file of files) {
  assert.match(file.sha256 ?? '', /^[0-9a-f]{64}$/, 'runtime identity uses a digest');
  assert(file.compressor?.name && file.compressor?.version, 'gzip names compressor version');
}
const runner = await readFile(new URL('./blocks-run.mjs', import.meta.url), 'utf8');
assert(!runner.includes('assert.deepEqual(runtime, earlier[2].sizes'), 'frozen check excludes compressor-dependent bytes');
const otherCompressor=structuredClone(runtime);
for(const files of Object.values(otherCompressor))for(const f of files){f.gzip++;f.compressor.version='different';}
sameRuntime(runtime,otherCompressor);
for(const field of ['raw','sha256']){
  const changed=structuredClone(runtime);changed.ring[0][field]=field==='raw'?0:'0'.repeat(64);
  assert.throws(()=>sameRuntime(changed,runtime),/raw bytes or digest/);
}
unchangedTree('unchanged','unchanged');assert.throws(()=>unchangedTree('clean','modified'),/plain check changes/);
console.log('artifact identity and compressor attribution: PASS');
