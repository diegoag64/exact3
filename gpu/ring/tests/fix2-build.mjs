import assert from 'node:assert/strict';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { testSource } from './access.mjs';
// Mutated copies live only in test output. Attacks import release code without a test seam.
export async function fix2Seeds(dist) {
  const runtime = await readFile('gpu/ring/ring.mjs', 'utf8'), reader = await readFile('gpu/ring/command-reader.mjs', 'utf8');
  for (const seed of ['prototype', 'dispatch', 'destroy-buffer', 'destroy-texture']) {
    let code = runtime, generated = reader;
    if (seed === 'prototype') code = code.replace('class FrameReader {', 'export class FrameReader {').replace('Object.freeze(FrameReader.prototype);', '');
    if (seed === 'dispatch') generated = generated.replace('const commandReaders=[];', 'export const commandReaders=[];').replace('Object.freeze(commandReaders);', '');
    if (seed.startsWith('destroy-')) {
      const kind = seed.endsWith('buffer') ? 'Buffer' : 'Texture', from = 'flush();const entry=this.#lookup(c.kind.name';
      assert(code.includes(from), 'Destroy seed still replaces the submission barrier');
      code = testSource(code.replace(from, `if(c.kind.name!=='${kind}')flush();const entry=this.#lookup(c.kind.name`));
    }
    assert(code !== runtime || generated !== reader, `${seed} must mutate the piece`);
    const dir = `${dist}/fix2-${seed}`; await mkdir(dir, {recursive: true});
    await writeFile(`${dir}/ring.mjs`, code.replace("from './reply-schema.mjs'", "from '../reply-schema.mjs'").replace("new URL('./fixture.wasm'", "new URL('../fixture.wasm'"));
    await writeFile(`${dir}/command-reader.mjs`, generated);
  }
}
