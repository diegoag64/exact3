import { assertBunVersion } from '../../web/bun-pin.mjs';
assertBunVersion();
// Loads the digest example built for wasm32 and prints the fixed stream's digests: as
// its sounds are, and through their filters and distance models.
const bytes = await Bun.file(process.argv[2]).arrayBuffer();
const { instance } = await WebAssembly.instantiate(bytes, {});
const hex = f => "0x" + BigInt.asUintN(64, f()).toString(16).padStart(16, "0");
console.log(hex(instance.exports.audio_digest), hex(instance.exports.audio_heard_digest));
