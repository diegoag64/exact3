import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { decodeFrame, encodeFrame } from './frame-codec.mjs';
export async function codec(seed = '') {
  const corpus = Buffer.from((await readFile('gpu/ring/tests/frame-cases.hex','utf8')).replace(/\s/g,''),'hex');
  let at = 0, cases = 0;
  while (at < corpus.length) {
    const n = corpus.readUInt32LE(at); at += 4;
    const bytes = corpus.subarray(at, at + n); at += n;
    const frame = decodeFrame(bytes, true);
    if (seed === 'codec-field') frame.bytes = new Uint8Array();
    assert.deepEqual(encodeFrame(frame), new Uint8Array(bytes), 'every generated command and descriptor field reencodes identically');
    for (const end of [0, 8, 16, bytes.length - 1]) assert.throws(() => decodeFrame(bytes.subarray(0, end), true));
    cases++;
  }
  assert(cases > 100 && at === corpus.length, 'complete exhaustive Rust corpus');
  console.log(JSON.stringify({ codecCases: cases, seed }));
  return cases;
}
if (import.meta.main) await codec(process.argv[2]);
