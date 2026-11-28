import { assertBunVersion } from '../../../../web/bun-pin.mjs';
assertBunVersion();
const [planar, spatial] = process.argv.slice(2);
const hex = (value) => '0x' + BigInt.asUintN(64, value).toString(16).padStart(16, '0');
for (const [dimension, path] of [['2d', planar], ['3d', spatial]]) {
  const { instance } = await WebAssembly.instantiate(await Bun.file(path).arrayBuffer());
  const { physics_digest, physics_swept_digest, physics_query_digest, physics_game_digest } = instance.exports;
  console.log(dimension + ' ' + hex(physics_digest()) + ' ' + hex(physics_swept_digest()) + ' ' + hex(physics_query_digest()) + ' ' + hex(physics_game_digest()));
}
