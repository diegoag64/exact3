import { readFile } from "node:fs/promises";

const path = process.argv[2];
if (!path) throw new Error("Pass the compiled sdk_replay.wasm path");
const { instance } = await WebAssembly.instantiate(await readFile(path));
const result = BigInt.asUintN(64, instance.exports.sdk_replay());
const bytes = new Uint8Array(instance.exports.memory.buffer, Number(result >> 32n), Number(result & 0xffffffffn));
const actual = new TextDecoder().decode(bytes);
const expected = await readFile(new URL("sdk-replay.tsv", import.meta.url), "utf8");
process.stdout.write(actual);
if (actual !== expected) {
    const want = expected.split("\n");
    const got = actual.split("\n");
    throw new Error(Array.from({ length: Math.max(want.length, got.length) }, (_, i) =>
        want[i] === got[i] ? "" : `${i + 1}\t${want[i]}\t${got[i]}`).filter(Boolean).join("\n"));
}
