import { assertBunVersion } from '../web/bun-pin.mjs';
assertBunVersion();
// Loads the fixture built for wasm32 and prints the pinned run's hash after 600 ticks.
const bytes = await Bun.file(process.argv[2]).arrayBuffer();
const { instance } = await WebAssembly.instantiate(bytes, {});
const hash = BigInt.asUintN(64, instance.exports.drift_hash(600));
console.log("0x" + hash.toString(16).padStart(16, "0"));
