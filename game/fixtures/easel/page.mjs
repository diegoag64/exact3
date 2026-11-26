/** Easel's page: pictures from files drawn by handle (sprites of both samplings, a tile atlas and a glyph set), the whole-game tier for its tiles. It holds no record: its reading sets the bar assets add (LLP 1183.006 §3 law 12). */
export default {
  name: 'easel',
  package: 'exact-game-easel',
  title: 'Easel',
  tier: 'whole',
  dist: 'web/dist',
  html: 'web/index.html',
  assets: 'assets',
  // The page's check's seeds: a development page that takes a record whatever its bytes
  // hash to, and one whose rebuilt device draws before it holds `start`.
  check: { seeds: ['digest-unchecked', 'rebuild-gate-open'] },
  record: { nightly: '', stable: '' },
  shaders: 'WGSL strings in fixture.wasm; each picture is a record in assets/',
  start: options => ({ every: options.every ?? 8 }),
  keys: {},
  // Names a delivery still holds until their owners change, as Drift's do. Each only falls.
  namesHeld: {
    nightly: ['Args', 'Entity', 'Entry', 'Layer', 'PagedMap', 'Pose', 'Quat', 'Sprite', 'Text', 'TileLayer', 'Vec3'],
    stable: ['Args', 'Cell', 'Entity', 'Entry', 'InHierarchy', 'Keeper', 'Layer', 'PagedMap', 'Pose', 'Prop', 'Quat', 'Sprite', 'Text', 'TileLayer', 'Transform', 'Vec3', 'WorldMatrix', 'WorldPose'],
  },
};
