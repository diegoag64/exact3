import { assertBunVersion } from '../../web/bun-pin.mjs';
assertBunVersion();
import assert from 'node:assert/strict';
const { instance } = await WebAssembly.instantiate(await Bun.file(process.argv[2]).arrayBuffer(), {});
const digest = BigInt.asUintN(64, instance.exports.fx_digest()).toString(16).padStart(16, '0');
assert.equal(digest, process.argv[3], 'particle bits differ');
console.log(`digest ${digest}`);
for (const count of [2880, 16384]) {
  for (let i = 0; i < 10; i++) instance.exports.fx_frame(count);
  const started = performance.now();
  for (let i = 0; i < 100; i++) instance.exports.fx_frame(count);
  console.log(`${count} ${((performance.now() - started) * 10).toFixed(3)} us/frame ${count * 64} bytes/frame`);
}
