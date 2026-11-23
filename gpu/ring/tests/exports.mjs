import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { account } from './wasm-bytes.mjs';
export function checkExports(module, development) {
  const names=WebAssembly.Module.exports(module).map(e=>e.name);
  assert(names.includes('fixture'),'encoding export exists in both builds');
  assert.equal(names.includes('prepare'),development,'only development exports the shared validator');
  assert.deepEqual(WebAssembly.Module.imports(module),[],'plain exports require no binding imports');
}
export async function exportsCheck() {
  for(const [path,development] of [['fixture.wasm',false],['development/fixture.wasm',true]]) {
    const module=await WebAssembly.compile(await readFile(`gpu/ring/dist/${path}`));checkExports(module,development);
    const named=await account(`gpu/ring/dist/${path}`);assert.equal((named.bodies.validator??0)>0,development,'only development retains validator bodies');
    assert.throws(()=>checkExports(module,!development),/only development/,'wrong build mode must be refused');
  }
  console.log('exports: release encoder and development validator; both wrong-mode seeds refused');
}
if(import.meta.main)await exportsCheck();
