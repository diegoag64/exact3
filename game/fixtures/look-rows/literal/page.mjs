export default {
  name: 'look-literals',
  package: 'exact-game-look-rows-literal',
  title: 'Look rows',
  html: '../web/index.html',
  tier: 'simple',
  entry: 'plain',
  dist: '../web/plain/dist',
  record: { nightly: 'look-rows-plain-nightly', stable: 'look-rows-plain-stable' },
  shaders: 'One sprite atlas and its shader in fixture.wasm',
  start: options => ({}),
  keys: {},
  namesHeld: { nightly: ['Args', 'Entity', 'Pose', 'Quat', 'Sprite', 'Vec3'], stable: ['Args', 'Body', 'Entity', 'InHierarchy', 'Pose', 'Quat', 'Sprite', 'Transform', 'Vec3', 'WorldMatrix', 'WorldPose'] },
};
