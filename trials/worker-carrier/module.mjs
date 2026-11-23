import assert from 'node:assert/strict';
import { brotliCompressSync, constants } from 'node:zlib';
import { readFileSync } from 'node:fs';

export const out = new URL('../../target/worker-carrier/', import.meta.url).pathname;
export const brotli = bytes => brotliCompressSync(bytes, {
  params: { [constants.BROTLI_PARAM_QUALITY]: 11 },
});

export function tool(name, ...args) {
  const result = Bun.spawnSync([out + name + '-tool', ...args], { stderr: 'pipe' });
  if (result.exitCode !== 0) throw Error(result.stderr.toString());
  return result.stdout.toString();
}

if (import.meta.main) {
  const readings = {};
  for (const name of ['full', 'size', 'home']) {
    const path = out + name + '.wasm';
    const bytes = readFileSync(path);
    const info = JSON.parse(tool('inspect', 'inspect', path));
    const module = new WebAssembly.Module(bytes);
    assert.deepEqual(info.imports.map(([namespace, key]) => [namespace, key]),
      WebAssembly.Module.imports(module).map(item => [item.module, item.name]));
    assert.deepEqual(info.exports.map(([key]) => key), WebAssembly.Module.exports(module).map(item => item.name));
    assert.deepEqual(info.imports, []);
    assert.equal(info.start, null);
    assert.equal(info.memories.length, 1);
    assert.equal(info.memories[0].shared, false);
    assert.equal(info.memories[0].memory64, false);
    if (name === 'home') assert.equal(info.memories[0].maximumPages, 1024);
    readings[name] = { raw: bytes.length, brotli: brotli(bytes).length, ...info };
  }
  console.log(JSON.stringify(readings, null, 2));
}
