// Each fixture links separately because page exports have the same names.
import { dirname, join, resolve } from 'node:path';
import { classify, heldToPin } from './places.mjs';
import { copyFileSync, writeFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { assertBunVersion } from '../../../game/web/bun-pin.mjs';
import { digest, PINNED } from '../../../game/fixtures/plant-life/art/pin.mjs';

assertBunVersion();

const root = resolve(import.meta.dir, '../../..');
const [out, profile] = process.argv.slice(2);

function run(args, options = {}) {
  const p = spawnSync(args[0], args.slice(1), { cwd: root, encoding: 'utf8',
    maxBuffer: 32 << 20, stdio: ['ignore', 'pipe', 'inherit'], ...options });
  if (p.status !== 0) {
    for (const line of (p.stdout || '').split('\n')) {
      if (line.startsWith('{')) {
        const row = JSON.parse(line);
        if (row.message?.rendered) process.stderr.write(row.message.rendered);
      }
    }
    if (!(p.stdout || '').startsWith('{')) process.stderr.write(p.stdout || '');
    throw Error(args[0] + ' failed: ' + (p.error || p.status));
  }
  return p.stdout;
}

const manifest = ['--manifest-path', 'game/Cargo.toml'];
const metadata = JSON.parse(run(['cargo', 'metadata', '--no-deps', '--format-version', '1',
  '--locked', ...manifest]));
const cases = classify(metadata, root);
for (const [kase, labels] of Object.entries(cases)) {
  writeFileSync(join(out, (kase || 'empty') + '.games'), labels.sort().join('\n'));
}
if (!cases['']) writeFileSync(join(out, 'empty.games'), '');

// Build in the game workspace so desktop and audio dependencies use its checked lock.
const release = profile === 'release';
const fixtures = { belfry: 'belfry', bridge: 'bridge', easel: 'easel', garden: 'plant-life',
  lantern: 'lantern-field', web_fixture: 'web-fixture', cubes: 'compare-browser',
  sounding: 'web-sounding', guide: 'guide', look_rows: 'look-rows-fixture',
  look_literal: 'look-rows-literal', options: 'compare' };
const packages = [...Object.values(fixtures), 'asset-bake'];
const result = run(['cargo', 'build', '--locked', ...manifest, ...(release ? ['--release'] : []),
  '--lib', '--message-format=json', ...packages.flatMap(p => ['-p', 'exact-game-' + p])]);
const libs = new Map();
const search = new Set();
for (const line of result.trim().split('\n')) {
  const row = JSON.parse(line);
  const lib = row.filenames?.find(f => f.endsWith('.rlib'));
  if (lib) libs.set(row.target.name.replaceAll('-', '_'), lib);
  for (const path of row.linked_paths || []) search.add(path);
}

// A game's assets are baked as its window's are: its own description, then the scene check.
// The two games' description examples share a file name, so each is built alone.
const executable = {};
for (const [name, args] of [['easel', ['-p', 'exact-game-easel', '--example', 'description']],
  ['plant-life', ['-p', 'exact-game-plant-life', '--example', 'description']],
  ['check', ['-p', 'exact-game-scene-text', '--bin', 'scene-check']]]) {
  const built = run(['cargo', 'build', '--locked', ...manifest, '--message-format=json', ...args]);
  const rows = built.trim().split('\n').map(line => JSON.parse(line)).filter(r => r.executable);
  if (rows.length !== 1) throw Error(`expected one executable for ${name}, built ${rows.length}`);
  const copy = join(out, name + '-tool');
  copyFileSync(rows[0].executable, copy);
  executable[name] = copy;
}

// Plant Life's art is written by its generator and held to its pin.
const art = join(out, 'plant-life-assets');
run([process.execPath, join(root, 'game/fixtures/plant-life/art/art.mjs'), join(art, 'art')]);
heldToPin(digest(join(art, 'art')), PINNED, process.platform);
for (const [game, assets] of [['easel', join(root, 'game/fixtures/easel/assets')],
  ['plant-life', art]]) {
  const description = join(out, game + '.description');
  run([executable[game], description]);
  run([executable.check, description, assets, '--assets', assets, join(out, game + '-baked')]);
}

const externs = ['exact_gpu_device', 'exact_game_core', 'exact_game_render_core', 'exact_game_web',
  'exact_game_asset', 'exact_game_asset_bake', 'exact_game_2d', 'exact_game_3d', 'exact_game_drift',
  'exact_game_fx', 'exact_game_mesh', 'exact_game_post', 'exact_game_tiles', 'exact_game_compare'];
for (const [cfg, game] of Object.entries(fixtures)) {
  const binary = join(out, cfg);
  run(['rustc', '--crate-name', 'fixture', '--edition=2024', '--cfg', cfg,
    '-C', 'opt-level=1', '-C', 'debug-assertions=' + (release ? 'no' : 'yes'),
    '-C', 'strip=debuginfo', '-L', 'dependency=' + dirname(libs.get('exact_game_core')),
    ...[...search].flatMap(p => ['-L', p]),
    '--extern', 'game=' + libs.get('exact_game_' + game.replaceAll('-', '_')),
    ...externs.flatMap(n => ['--extern', n + '=' + libs.get(n)]),
    join(import.meta.dir, cfg === 'options' ? 'enumerate.rs' : 'guest.rs'), '-o', binary]);
  run([binary, out, game]);
  if (cfg === 'garden' || cfg === 'lantern') run([binary, out, 'native-' + game]);
}
