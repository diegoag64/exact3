// Every door that works under Bun refuses one older than the tree's pin before it works,
// and accepts the pin and anything newer. Each door is run under a stand-in Bun: a
// preload that reports another `process.versions.bun` and refuses and logs every spawn,
// with a `cargo` on the path that logs too. `bun test game/web/tests/bun-pin.test.mjs`.
import assert from 'node:assert/strict';
import { afterAll, describe, test } from 'bun:test';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';

const ROOT = resolve(import.meta.dir, '../../..');
const PIN = /^bun@(.+)$/.exec(JSON.parse(readFileSync(join(ROOT, 'package.json'), 'utf8')).packageManager)[1];
const scratch = mkdtempSync(join(tmpdir(), 'bun-pin-'));
afterAll(() => rmSync(scratch, { recursive: true, force: true }));
const preload = join(scratch, 'stand-in.mjs'), bin = join(scratch, 'bin');
writeFileSync(preload, `import { appendFileSync } from 'node:fs';
Object.defineProperty(process.versions, 'bun', { value: process.env.DOOR_VERSION });
for (const k of ['spawn', 'spawnSync']) Bun[k] = command => {
  appendFileSync(process.env.DOOR_LOG, JSON.stringify(Array.isArray(command) ? command : command.cmd) + '\\n');
  throw Error('the stand-in refuses a spawn');
};
`);
mkdirSync(bin); writeFileSync(join(bin, 'cargo'), '#!/bin/sh\necho "[\\"cargo\\"]" >> "$DOOR_LOG"\nexit 1\n'); chmodSync(join(bin, 'cargo'), 0o755);
let runs = 0;
function door(args, { version = '0.1.0', cwd = ROOT, env = {} } = {}) {
  const log = join(scratch, `log-${runs++}`); writeFileSync(log, '');
  const command = args[0] === 'bun' ? [process.execPath, ...args.slice(1)] : args;
  const child = Bun.spawnSync(command, { cwd, stdout: 'pipe', stderr: 'pipe', timeout: 60000, env: { ...process.env, PATH: `${bin}:${dirname(process.execPath)}:${process.env.PATH}`, BUN_OPTIONS: `--preload ${preload}`, DOOR_VERSION: version, DOOR_LOG: log, ...env } });
  return { status: child.exitCode, err: child.stderr.toString(), spawned: readFileSync(log, 'utf8').split('\n').filter(Boolean) };
}
const REFUSAL = new RegExp(`Bun 0\\.1\\.0 is older than the pinned Bun ${PIN.replaceAll('.', '\\.')}; fix: run \\$HOME/\\.bun-${PIN.replaceAll('.', '\\.')}/bin/bun`);
function refused(result, what) {
  assert.notEqual(result.status, 0, `${what} ran under an older Bun`);
  assert.deepEqual(result.spawned, [], `${what} spawned under an older Bun`);
  assert.match(result.err, REFUSAL, `${what} names both Buns and the pinned one's place`);
}

function filesUnder(directory, accept) {
  const found = [];
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    if (entry.isDirectory() && !['assets', 'dist', 'node_modules', 'target'].includes(entry.name)) found.push(...filesUnder(join(directory, entry.name), accept));
    else if (entry.isFile() && accept(entry.name, join(directory, entry.name))) found.push(join(directory, entry.name));
  }
  return found;
}
const relative = file => file.slice(ROOT.length + 1);
const allMjs = filesUnder(ROOT, name => name.endsWith('.mjs')).map(relative).filter(file => file.startsWith('game/') || file.startsWith('gpu/'));
const common = (a, b) => {
  const left = a.split('/'), right = b.split('/');
  let n = 0;
  while (left[n] === right[n]) n++;
  return n;
};
function resolveCommand(source, written) {
  written = written.replaceAll('\\/', '/').replace(/^\.\//, '');
  for (const candidate of [written, relative(resolve(dirname(join(ROOT, source)), written))]) if (allMjs.includes(candidate)) return candidate;
  const suffix = written.replace(/^.*\$(?:\{)?\w+(?:\})?\//, '').replace(/^(?:\.\.\/)+/, '');
  const candidates = allMjs.filter(file => file.endsWith('/' + suffix) || file === suffix)
    .sort((a, b) => common(source, b) - common(source, a) || a.localeCompare(b));
  if (candidates.length) return candidates[0];
  assert(!/^(?:game|gpu)\//.test(written), `${source} runs ${written}, which names no .mjs under game/ or gpu/`);
  return null;
}
function commandsIn(source, kind) {
  const text = readFileSync(join(ROOT, source), 'utf8'), found = [];
  const add = written => { const resolved = resolveCommand(source, written); if (resolved) found.push(resolved); };
  if (kind !== 'script') {
    for (const match of text.matchAll(/\bbun\s+(?!test\b|-e\b)([^\s`'";|&()]+\.mjs)\b/g)) add(match[1]);
  } else {
    const code = text.split('\n').filter(line => !/^\s*(?:#|\/\/)/.test(line)).join('\n');
    if (/\.(?:mjs|js)$/.test(source)) {
      for (const match of code.matchAll(/\[\s*(?:['"]bun['"]|process\.execPath)\s*,\s*['"]([^'"]+\.mjs)['"]/g)) add(match[1]);
      for (const match of code.matchAll(/\[\s*(?:['"]bun['"]|process\.execPath)\s*,\s*join\(import\.meta\.dir,\s*['"]([^'"]+\.mjs)['"]\)/g)) add(match[1]);
      if (/\[\s*(?:['"]bun['"]|process\.execPath)\s*,\s*import\.meta\.path/.test(code)) found.push(source);
    } else {
      for (const match of code.matchAll(/\bbun\s+(?!test\b|-e\b)(?:"([^"\n]*\.mjs)"|([^\s`'";|&()]+\.mjs))/g)) add(match[1] ?? match[2]);
    }
  }
  return found;
}
function commandedDoors() {
  const units = filesUnder(join(ROOT, 'loop/tables/units'), name => name.endsWith('.toml')).map(relative);
  const readmes = [...filesUnder(join(ROOT, 'game'), name => name === 'README.md'), ...filesUnder(join(ROOT, 'gpu'), name => name === 'README.md')].map(relative);
  const scripts = filesUnder(join(ROOT, 'game'), (name, file) => /\.(?:mjs|js|sh)$/.test(name) || readFileSync(file, 'utf8').startsWith('#!'))
    .concat(filesUnder(join(ROOT, 'gpu'), (name, file) => /\.(?:mjs|js|sh)$/.test(name) || readFileSync(file, 'utf8').startsWith('#!'))).map(relative);
  return [...new Set([
    ...units.flatMap(file => commandsIn(file, 'declared')),
    ...['game/GUIDE.md', ...readmes].flatMap(file => commandsIn(file, 'declared')),
    ...scripts.flatMap(file => commandsIn(file, 'script')),
  ])].sort();
}

test('every declared or launched Bun command asks the shared guard before work', () => {
  const commands = commandedDoors();
  const missing = commands.filter(file => !/\bassertBunVersion\(\);/.test(readFileSync(join(ROOT, file), 'utf8')));
  console.log(JSON.stringify({ bunCommandCount: commands.length, commands }));
  assert.deepEqual(missing, [], `Bun command entries without the guard: ${missing.join(', ')}`);
  const seeded = readFileSync(join(ROOT, 'game/web/build.mjs'), 'utf8').replace(/^ *assertBunVersion\(\);\n/m, '');
  assert(!/\bassertBunVersion\(\);/.test(seeded), 'the missing-guard seed is refused');
});

test('a Bun child names the executable running its parent', () => {
  const source = readFileSync(join(ROOT, 'game/fixtures/plant-life/art/pin.mjs'), 'utf8');
  assert.match(source, /Bun\.spawnSync\(\[process\.execPath,/);
  assert.doesNotMatch(source, /Bun\.spawnSync\(\[['"]bun['"],/);
  const bare = allMjs.filter(file => file !== 'game/web/tests/bun-pin.test.mjs' && file !== 'game/fixtures/lantern-field/web/build.mjs')
    .flatMap(file => readFileSync(join(ROOT, file), 'utf8').split('\n').flatMap((line, i) => line.includes("['bun',") || line.includes('["bun",') ? [`${file}:${i + 1}`] : []));
  assert.deepEqual(bare, [], `bare Bun child executables: ${bare.join(', ')}`);
});
// A copy of a door with its relative imports made absolute, so a mutation runs from the scratch directory.
function copied(file, edit) {
  const from = join(ROOT, file), text = readFileSync(from, 'utf8').replace(/from '(\.\.?\/[^']+)'/g, (_, path) => `from '${resolve(dirname(from), path)}'`);
  const seeded = edit(text);
  assert.notEqual(seeded, text, `the seed changes ${file}`);
  const to = join(scratch, `seed-${runs}-${file.replaceAll('/', '-')}`); writeFileSync(to, seeded);
  return to;
}
const CHECKS = ['game/web/check.mjs', ...['belfry', 'bridge', 'easel', 'lantern-field', 'plant-life'].map(f => `game/fixtures/${f}/web/check.mjs`)];
const ART = 'game/fixtures/plant-life/assets/art';
function artDoor(pin) {
  const out = join(scratch, `art-${runs}`); mkdirSync(out); writeFileSync(join(out, 'kept'), '');
  refused(door(['bun', pin, out]), "the art's make");
  assert.deepEqual(readdirSync(out), ['kept'], "the art's make changed its directory");
}
const artState = () => existsSync(join(ROOT, ART)) ? statSync(join(ROOT, ART)).mtimeMs : null;

describe('an older Bun does no work at any door', () => {
  test('the page build', () => {
    const dist = join(scratch, 'dist');
    refused(door(['bun', 'game/web/build.mjs', '--game', 'drift'], { env: { GAME_WEB_DIST: dist } }), 'the page build');
    assert(!existsSync(dist), 'the page build made its output directory');
  });
  test("Plant Life's own build, from its own directory", () => {
    const before = artState();
    refused(door(['bun', 'build.mjs'], { cwd: join(ROOT, 'game/fixtures/plant-life') }), "Plant Life's build");
    assert.equal(artState(), before, "Plant Life's build touched its art");
  });
  test("the art's make, and scripts/art through it", () => {
    artDoor('game/fixtures/plant-life/art/pin.mjs');
    artDoor('game/fixtures/plant-life/art/art.mjs');
    const before = artState();
    refused(door(['sh', 'game/fixtures/plant-life/scripts/art']), 'scripts/art');
    assert.equal(artState(), before, 'scripts/art touched the art');
  });
  test('the digest, optimizer and fixture drive commands', () => {
    for (const file of ['game/scripts/digests.mjs', 'game/scripts/optimizer.mjs', 'game/fixtures/plant-life/scripts/drive.mjs']) {
      refused(door(['bun', file]), file);
    }
  });
  for (const file of CHECKS) test(file, () => refused(door(['bun', file]), file), 60000);
});

test('a pinned parent starts its child with the pinned executable even when an older stand-in is first on PATH', () => {
  const fake = join(bin, 'bun'), log = join(scratch, 'mixed-bun.log'), out = join(scratch, 'mixed-art');
  writeFileSync(fake, '#!/bin/sh\nprintf "older stand-in ran\\n" >> "$MIXED_LOG"\nexit 71\n'); chmodSync(fake, 0o755); writeFileSync(log, '');
  const env = { ...process.env, PATH: `${bin}:${process.env.PATH}`, MIXED_LOG: log };
  delete env.BUN_OPTIONS;
  const run = Bun.spawnSync([process.execPath, join(ROOT, 'game/fixtures/plant-life/art/pin.mjs'), out], { cwd: ROOT, stdout: 'pipe', stderr: 'pipe', env, timeout: 60000 });
  assert.equal(run.exitCode, 0, run.stderr.toString());
  assert.equal(readFileSync(log, 'utf8'), '', 'the older Bun on PATH did not run');
  assert(existsSync(join(out, 'meadow.glb')), 'the pinned child wrote the art');

  const seeded = copied('game/fixtures/plant-life/art/pin.mjs', text => text.replace('[process.execPath,', "['bun',"));
  const seededOut = join(scratch, 'mixed-seeded');
  const refusedRun = Bun.spawnSync([process.execPath, seeded, seededOut], { cwd: ROOT, stdout: 'pipe', stderr: 'pipe', env, timeout: 60000 });
  assert.notEqual(refusedRun.exitCode, 0, 'the bare-bun seed unexpectedly passed');
  assert.match(readFileSync(log, 'utf8'), /older stand-in ran/, 'the mixed-executable check refuses a bare Bun child');
});

describe('the pin is a minimum', () => {
  test('the pin and a newer Bun pass the guard and reach the door\'s own refusal', async () => {
    const { assertBunVersion } = await import('../bun-pin.mjs');
    for (const running of [PIN, '1.4.10', '1.5.0', '2.0.0']) assert.doesNotThrow(() => assertBunVersion(running, 'bun@1.4.2'), running);
    for (const running of ['1.4.1', '1.3.12', '0.9.9']) assert.throws(() => assertBunVersion(running, 'bun@1.4.2'), /is older than the pinned Bun 1\.4\.2/, running);
    assert.throws(() => assertBunVersion('1.4.2', 'npm@10.0.0'), /is not a Bun version; fix: write bun@/);
    for (const version of [PIN, '99.0.0']) {
      const result = door(['bun', 'game/web/build.mjs', '--game', 'no-such-game'], { version });
      assert.notEqual(result.status, 0);
      assert.doesNotMatch(result.err, /older than the pinned/, version);
      assert.match(result.err, /unknown game "no-such-game"/, `${version} reaches the build`);
    }
  });
});

// Seeds: each performs a door's old behaviour, a guard after the work or none, and is refused by the door's check.
const unguarded = text => text
  .replace(/^const \{ assertBunVersion \} = await import\('\.\.\/\.\.\/\.\.\/web\/bun-pin\.mjs'\)\.catch\(\(\) =>\n  import\(`\$\{process\.cwd\(\)\}\/\.\.\/\.\.\/web\/bun-pin\.mjs`\),\n\);\nassertBunVersion\(\);\n/m, '')
  .replace(/^ *assertBunVersion\(\);\n/m, '');
describe('a guard that runs after the work is refused', () => {
  test("Plant Life's build checking the pin after an unguarded make has written its art", () => {
    const out = join(scratch, 'seeded-plant-life'); mkdirSync(out);
    const pin = copied('game/fixtures/plant-life/art/pin.mjs', unguarded);
    const build = copied('game/fixtures/plant-life/build.mjs', text => text.replace(/^assertBunVersion\(\);\n(make\(.*\);)$/m, '$1\nassertBunVersion();')
      .replace(/from '[^']*\/art\/pin\.mjs'/, `from '${pin}'`).replace("join(import.meta.dir, 'assets/art')", JSON.stringify(out)));
    assert.throws(() => refused(door(['bun', build]), 'the seeded build'), /spawned under an older Bun/);
  });
  test("the art's make checking the pin after it clears its directory", () => {
    const pin = copied('game/fixtures/plant-life/art/pin.mjs', text => text.replace(/(export function make\(dir\) \{\n)( *assertBunVersion\(\);\n)( *rmSync.*\n)/, '$1$3$2'));
    assert.throws(() => artDoor(pin), /changed its directory|ENOENT/);
  });
  test('the art generator without its guard', () => {
    const art = copied('game/fixtures/plant-life/art/art.mjs', unguarded);
    writeFileSync(join(scratch, 'crops.json'), readFileSync(join(ROOT, 'game/fixtures/plant-life/art/crops.json')));
    assert.throws(() => artDoor(art), /ran under an older Bun/);
  }, 60000);
});
