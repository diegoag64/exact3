const bytes = await Bun.file(process.argv[2]).arrayBuffer();
const { instance } = await WebAssembly.instantiate(bytes, {});
console.log(`0x${instance.exports.lantern_field_hash().toString(16).padStart(16, "0")}`);
