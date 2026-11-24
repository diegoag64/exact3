if (process.argv.length !== 4) {
  console.error('usage: architectures.mjs <wasm> <drive-file>');
  process.exit(2);
}
const moduleBytes = await Bun.file(process.argv[2]).arrayBuffer();
const drive = new Uint8Array(await Bun.file(process.argv[3]).arrayBuffer());
const { instance } = await WebAssembly.instantiate(moduleBytes, {});
const { memory, exact_scenario_drive_alloc: alloc, exact_scenario_drive: run, exact_scenario_drive_free_bytes: freeBytes, exact_scenario_drive_free_words: freeWords } = instance.exports;
const assertSameInput = (actual, expected) => {
  if (actual.length !== expected.length || !actual.every((byte, index) => byte === expected[index])) throw new Error('wasm input differs from the encoded native drive');
};
const input = alloc(drive.length);
new Uint8Array(memory.buffer, input, drive.length).set(drive);
const copied = new Uint8Array(memory.buffer, input, drive.length);
assertSameInput(copied, drive);
if (drive.length !== 0) {
  const altered = drive.slice();
  altered[0] ^= 1;
  let refused = false;
  try { assertSameInput(altered, drive); } catch { refused = true; }
  if (!refused) throw new Error('altered wasm drive input was accepted');
}
const result = BigInt.asUintN(64, run(input, drive.length));
const output = Number(result & 0xffff_ffffn);
const length = Number(result >> 32n);
const words = Array.from(new BigUint64Array(memory.buffer, output, length), value => BigInt.asUintN(64, value));
freeWords(output, length);
freeBytes(input, drive.length);
const hex = value => `0x${BigInt.asUintN(64, value).toString(16).padStart(16, "0")}`;
if (hex(-1n) !== '0xffffffffffffffff') throw new Error('unsigned wasm hash normalization failed');
for (let index = 0; index < words.length; index += 3) {
  console.log(`${words[index]} ${hex(words[index + 1])} ${hex(words[index + 2])}`);
}
