/** A host-owned count over the canvas, with valued messages and a held action. */
export default {
  name: 'host-count', package: 'exact-game-bridge', title: 'A world and its HUD', tier: 'simple',
  html: 'web/index.html',
  shaders: 'a circle in the world; the count and buttons are HTML',
  start: options => ({ names: options.names ?? 1, automatic: !!options.automatic, paused: !!options.paused, large: !!options.large }),
  keys: { KeyD: 'move', ArrowRight: 'move' },
  namesHeld: {
    nightly: ['Args', 'Entity', 'Pose', 'Quat', 'Shape', 'Sprite', 'Vec3'],
    stable: ['Args', 'Counter', 'Entity', 'InHierarchy', 'Pose', 'Quat', 'Shape', 'Sprite', 'Transform', 'Vec3', 'WorldMatrix', 'WorldPose'],
  },
};
