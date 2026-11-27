import { assertBunVersion } from '../../web/bun-pin.mjs';
assertBunVersion();
const bytes = await Bun.file(process.argv[2]).arrayBuffer();
const { instance } = await WebAssembly.instantiate(bytes, {});
const digest = BigInt.asUintN(64, instance.exports.text_layout_hash());
console.log("0x" + digest.toString(16).padStart(16, "0"));
