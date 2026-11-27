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
writeFileSync(preload, `import { mock } from 'bun:test';
import * as fs from 'node:fs';
import * as fsp from 'node:fs/promises';
import * as child from 'node:child_process';
Object.defineProperty(process.versions, 'bun', { value: process.env.DOOR_VERSION });
const note = (kind, value) => fs.appendFileSync(process.env.DOOR_LOG, JSON.stringify({ kind, value: String(value) }) + '\\n');
if (process.env.DOOR_VERSION === '0.1.0') {
const originalFs = { readFileSync: fs.readFileSync, readFile: fs.readFile };
const originalFspRead = fsp.readFile;
const originalBun = { file: Bun.file, write: Bun.write, dlopen: Bun.dlopen };
const mockedFs = { ...fs };
for (const name of ['readFileSync', 'readFile']) mockedFs[name] = function (path, ...args) { note('read', path); return originalFs[name](path, ...args); };
for (const name of ['writeFileSync', 'writeFile', 'mkdirSync', 'rmSync']) mockedFs[name] = path => { note('write', path); throw Error('the stand-in refuses a write'); };
mock.module('node:fs', () => mockedFs);
mock.module('node:fs/promises', () => ({ ...fsp, readFile: async (path, ...args) => { note('read', path); return originalFspRead(path, ...args); }, writeFile: async path => { note('write', path); throw Error('the stand-in refuses a write'); } }));
const mockedChild = { ...child };
for (const name of ['spawn', 'spawnSync', 'exec', 'execSync', 'execFile', 'execFileSync']) mockedChild[name] = command => { note('spawn', command); throw Error('the stand-in refuses a spawn'); };
mock.module('node:child_process', () => mockedChild);
for (const k of ['spawn', 'spawnSync']) Bun[k] = command => {
  note('spawn', Array.isArray(command) ? command : command.cmd);
  throw Error('the stand-in refuses a spawn');
};
for (const k of ['file', 'write']) Bun[k] = (...args) => {
  if (k === 'file' && typeof args[0] === 'number') return originalBun.file(...args);
  note(k === 'file' ? 'read' : 'write', args[0]);
  throw Error('the stand-in refuses Bun.' + k);
};
const originalFetch = globalThis.fetch;
globalThis.fetch = input => { note('fetch', input); throw Error('the stand-in refuses fetch'); };
const OriginalWorker = globalThis.Worker;
globalThis.Worker = class extends OriginalWorker {
  constructor(specifier) { note('worker', specifier); throw Error('the stand-in refuses a worker'); }
};
const originalDlopen = process.dlopen;
process.dlopen = (module, path) => { note('native', path); throw Error('the stand-in refuses a native module'); };
if (originalBun.dlopen) Bun.dlopen = path => { note('native', path); throw Error('the stand-in refuses a native module'); };
}
`);
mkdirSync(bin); writeFileSync(join(bin, 'cargo'), '#!/bin/sh\necho \'{"kind":"spawn","value":"cargo"}\' >> "$DOOR_LOG"\nexit 1\n'); chmodSync(join(bin, 'cargo'), 0o755);
let runs = 0;
function listing(root) {
  const found = [];
  const walk = (directory, prefix = '') => {
    for (const entry of readdirSync(directory, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      const name = prefix ? `${prefix}/${entry.name}` : entry.name, path = join(directory, entry.name);
      if (entry.isDirectory()) { found.push(`directory ${name}`); walk(path, name); }
      else if (entry.isFile()) found.push(`file ${name} ${readFileSync(path).toString('base64')}`);
      else found.push(`other ${name}`);
    }
  };
  walk(root);
  return found;
}
function treeListing() {
  const result = Bun.spawnSync(['git', 'status', '--porcelain', '--untracked-files=all'], { cwd: ROOT, stdout: 'pipe', stderr: 'pipe' });
  assert.equal(result.exitCode, 0, result.stderr.toString());
  return result.stdout.toString();
}
function door(args, { version = '0.1.0', cwd = ROOT, env = {}, prepare } = {}) {
  const id = runs++, log = join(scratch, `log-${id}`), home = join(scratch, `home-${id}`), temp = join(scratch, `temp-${id}`);
  mkdirSync(home); mkdirSync(temp); writeFileSync(log, '');
  const prepared = prepare?.({ home, temp }) ?? {};
  const before = { home: listing(home), temp: listing(temp), tree: treeListing() };
  const command = args[0] === 'bun' ? [process.execPath, ...args.slice(1)] : args;
  const child = Bun.spawnSync(command, { cwd, stdout: 'pipe', stderr: 'pipe', timeout: 60000, env: { ...process.env, HOME: home, TMPDIR: temp, TMP: temp, TEMP: temp, BUN_RUNTIME_TRANSPILER_CACHE_PATH: '0', PATH: `${bin}:${dirname(process.execPath)}:${process.env.PATH}`, BUN_OPTIONS: `--preload ${preload}`, DOOR_VERSION: version, DOOR_LOG: log, ...env, ...prepared } });
  const after = { home: listing(home), temp: listing(temp), tree: treeListing() };
  const changed = Object.keys(before).filter(place => JSON.stringify(before[place]) !== JSON.stringify(after[place]))
    .map(place => ({ kind: 'write', value: `${place}: ${JSON.stringify(before[place])} -> ${JSON.stringify(after[place])}` }));
  return { status: child.exitCode, err: child.stderr.toString(), observed: [...readFileSync(log, 'utf8').split('\n').filter(Boolean).map(JSON.parse), ...changed] };
}
const REFUSAL = new RegExp(`Bun 0\\.1\\.0 is older than the pinned Bun ${PIN.replaceAll('.', '\\.')}`);
function refused(result, what) {
  assert.notEqual(result.status, 0, `${what} ran under an older Bun`);
  const packageReads = result.observed.filter(row => row.kind === 'read' && row.value.replace(/^file:\/\//, '') === join(ROOT, 'package.json'));
  const allowed = row => row.kind === 'read' && (row.value.replace(/^file:\/\//, '') === join(ROOT, 'package.json') || row.value.replace(/^file:\/\//, '').endsWith('.mjs'));
  assert.deepEqual(result.observed.filter(row => !allowed(row)), [], `${what} did work before refusing`);
  assert.match(result.err, REFUSAL, `${what} names both Buns`);
  assert(packageReads.length >= 1, `${what} reads package.json before refusing: ${JSON.stringify(result.observed)}`);
}

function filesUnder(directory, accept) {
  const found = [];
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    if (entry.isDirectory() && !entry.name.startsWith('.') && !['assets', 'dist', 'node_modules', 'target'].includes(entry.name)) found.push(...filesUnder(join(directory, entry.name), accept));
    else if (entry.isFile() && accept(entry.name, join(directory, entry.name))) found.push(join(directory, entry.name));
  }
  return found;
}
const relative = (root, file) => file.slice(root.length + 1);
const modulesUnder = root => filesUnder(root, name => name.endsWith('.mjs')).map(file => relative(root, file)).filter(file => file.startsWith('game/') || file.startsWith('gpu/'));
const allMjs = modulesUnder(ROOT);
const common = (a, b) => {
  const left = a.split('/'), right = b.split('/');
  let n = 0;
  while (left[n] === right[n]) n++;
  return n;
};
function resolveCommand(source, written, root = ROOT, modules = allMjs) {
  written = written.replaceAll('\\/', '/').replace(/^\.\//, '');
  if (written.includes('\\.')) return null;
  for (const candidate of [written, relative(root, resolve(dirname(join(root, source)), written))]) if (modules.includes(candidate)) return candidate;
  const suffix = written.replace(/^.*\$(?:\{)?\w+(?:\})?\//, '').replace(/^(?:\.\.\/)+/, '');
  const candidates = modules.filter(file => file.endsWith('/' + suffix) || file === suffix)
    .sort((a, b) => common(source, b) - common(source, a) || a.localeCompare(b));
  if (candidates.length) return candidates[0];
  assert(!/^(?:game|gpu)\//.test(written), `${source} runs ${written}, which names no .mjs under game/ or gpu/`);
  return null;
}
function commandsIn(source, kind, text, root = ROOT, modules = allMjs, origins) {
  text ??= readFileSync(join(root, source), 'utf8');
  const found = [];
  const add = (written, at = 0) => {
    const resolved = resolveCommand(source, written, root, modules);
    if (resolved) {
      found.push(resolved);
      origins?.push({ command: resolved, launcher: source, line: text.slice(0, at).split('\n').length });
    }
  };
  const code = kind === 'script' ? text.split('\n').map(line => /^\s*(?:#|\/\/)/.test(line) ? '' : line).join('\n') : text;
  for (const match of code.matchAll(/\bbun\s+(?!test\b|-e\b)(?:run\s+)?([^\s`'";|&()]+\.mjs)\b/g)) add(match[1], match.index);
  if (kind === 'script') {
    if (/\.(?:mjs|js)$/.test(source)) {
      for (const match of code.matchAll(/\[\s*(?:['"]bun['"]|process\.execPath)\s*,\s*['"]([^'"]+\.mjs)['"]/g)) add(match[1], match.index);
      for (const match of code.matchAll(/\[\s*(?:['"]bun['"]|process\.execPath)\s*,\s*join\(import\.meta\.dir,\s*['"]([^'"]+\.mjs)['"]\)/g)) add(match[1], match.index);
      const self = code.match(/\[\s*(?:['"]bun['"]|process\.execPath)\s*,\s*import\.meta\.path/);
      if (modules.includes(source) && self) { found.push(source); origins?.push({ command: source, launcher: source, line: code.slice(0, self.index).split('\n').length }); }
    } else {
      for (const match of code.matchAll(/\bbun\s+(?!test\b|-e\b)(?:run\s+)?(?:"([^"\n]*\.mjs)"|([^\s`'";|&()]+\.mjs))/g)) add(match[1] ?? match[2], match.index);
    }
  }
  if (modules.includes(source) && /^#!\/usr\/bin\/env bun\b/m.test(text)) { found.push(source); origins?.push({ command: source, launcher: source, line: 1 }); }
  for (const match of text.matchAll(/Command::new\(['"]bun['"]\)[\s\S]{0,400}?\.arg\([\s\S]{0,120}?['"]([^'"]+\.mjs)['"]/g)) add(match[1], match.index);
  for (const match of text.matchAll(/Command::new\(['"]bun['"]\)[\s\S]{0,400}?\.args\(\s*\[[\s\S]{0,200}?['"]([^'"]+\.mjs)['"]/g)) add(match[1], match.index);
  return [...new Set(found)];
}
function commandDiscovery(root = ROOT, { scanLaunchers = true } = {}) {
  const modules = root === ROOT ? allMjs : modulesUnder(root);
  const origins = [];
  const launchers = scanLaunchers ? filesUnder(root, (name, file) => !file.endsWith('/game/web/tests/bun-pin.test.mjs') && (/\.(?:mjs|js|sh|rs|toml|json)$/.test(name) || file.endsWith('/game/GUIDE.md') || name === 'README.md' || readFileSync(file, 'utf8').startsWith('#!'))).map(file => relative(root, file)) : [];
  const imported = new Set(modules.flatMap(source => {
    const text = readFileSync(join(root, source), 'utf8'), found = [];
    for (const match of text.matchAll(/(?:\bfrom\s*|\bimport\s*\(?)['"]([^'"]+\.mjs)['"]/g)) {
      const resolved = resolveCommand(source, match[1], root, modules); if (resolved) found.push(resolved);
    }
    return found;
  }));
  const unimported = modules.filter(file => {
    if (file.endsWith('.test.mjs') || ['page.mjs', 'worker.mjs', 'worklet.mjs'].includes(file.split('/').at(-1)) || file === 'game/dev/panel.mjs' || imported.has(file)) return false;
    if (!file.includes('/tests/')) return true;
    return /\b(?:Bun\.)?spawn(?:Sync)?\(|\bexecFileSync\(|from ['"]node:child_process['"]/.test(readFileSync(join(root, file), 'utf8'));
  });
  const commands = [...new Set([
    ...launchers.flatMap(file => commandsIn(file, /\.(?:mjs|js|sh)$/.test(file) || readFileSync(join(root, file), 'utf8').startsWith('#!') ? 'script' : 'launcher', undefined, root, modules, origins)),
    ...unimported,
  ])].sort();
  return { commands, origins };
}
const commandedDoors = (root = ROOT, options) => commandDiscovery(root, options).commands;
function missingGuardMessage(missing, origins = []) {
  const launched = missing.flatMap(command => origins.filter(origin => origin.command === command)
    .map(origin => `${origin.launcher}:${origin.line}`));
  const where = [...new Set(launched)];
  return `Bun command entries without the guard: ${missing.join(', ')}${where.length ? `\nstarted by: ${where.join(', ')}` : ''}\nfix: import { assertBunVersion } from the command's relative path to game/web/bun-pin.mjs first, then call assertBunVersion(); as the next statement`;
}

test('Rust, shell and package launch forms enter the census', () => {
  const fixtures = [
    ['fixture.rs', 'launcher', 'Command::new("bun").arg("game/scenario/tests/wasm_drive.mjs")', 'game/scenario/tests/wasm_drive.mjs'],
    ['fixture.sh', 'script', 'bun game/store/tests/limits.mjs', 'game/store/tests/limits.mjs'],
    ['package.json', 'launcher', '{"scripts":{"check":"bun game/trials/compare/browser/profiles.mjs"}}', 'game/trials/compare/browser/profiles.mjs'],
  ];
  for (const [source, kind, text, expected] of fixtures) assert.deepEqual(commandsIn(source, kind, text), [expected]);
  const rustOnlyWithoutGuard = new Map([['game/scenario/tests/wasm_drive.mjs', 'console.log("work");']]);
  assert.deepEqual([...rustOnlyWithoutGuard].filter(([, text]) => !/\bassertBunVersion\(\);/.test(text)).map(([file]) => file), ['game/scenario/tests/wasm_drive.mjs'], 'the Rust-only no-guard seed is refused');
});

test('temporary Rust, shell and package launchers alone enter discovery and the refusal check', () => {
  const forms = [
    ['rust', 'launcher.rs', 'Command::new("bun").args(["run", "game/commands/rust.mjs"]);\n'],
    ['shell', 'launcher.sh', 'bun run game/commands/shell.mjs\n'],
    ['package', 'package.json', '{"scripts":{"check":"bun run game/commands/package.mjs"}}\n'],
  ];
  for (const [name, launcher, text] of forms) {
    const fixture = join(scratch, `discovery-${name}`), command = `game/commands/${name}.mjs`;
    mkdirSync(join(fixture, 'game', 'commands'), { recursive: true });
    mkdirSync(join(fixture, 'game', 'importers', name), { recursive: true });
    writeFileSync(join(fixture, command), 'console.log("work");\n');
    writeFileSync(join(fixture, 'game', 'importers', name, 'page.mjs'), `import '../../commands/${name}.mjs';\n`);
    assert(!commandedDoors(fixture).includes(command), `${command} is absent before its launcher exists`);
    writeFileSync(join(fixture, launcher), text);
    assert(!commandedDoors(fixture, { scanLaunchers: false }).includes(command), 'the removed-launcher-scanning seed loses the command');
    assert(commandedDoors(fixture).includes(command), `${command} enters through ${launcher}`);
    assert.throws(() => refused(door(['bun', command], { cwd: fixture }), command), /ran under an older Bun/);
  }
});

test('the guide and READMEs restore their three documented commands', () => {
  const commands = new Set(commandedDoors());
  for (const command of ['game/web/tests/deadlines.test.mjs', 'gpu/web/tests/qualification.mjs', 'gpu/ring/tests/wasm-bytes.mjs']) {
    assert(commands.has(command), `${command} enters from its documentation`);
  }
});

test('every declared or launched Bun command asks the shared guard before work', () => {
  const { commands, origins } = commandDiscovery();
  const missing = commands.filter(file => !/\bassertBunVersion\(\);/.test(readFileSync(join(ROOT, file), 'utf8')));
  console.log(JSON.stringify({ bunCommandCount: commands.length, commands }));
  assert.deepEqual(missing, [], missingGuardMessage(missing, origins));
  const seeded = readFileSync(join(ROOT, 'game/web/build.mjs'), 'utf8').replace(/^ *assertBunVersion\(\);\n/m, '');
  assert(!/\bassertBunVersion\(\);/.test(seeded), 'the missing-guard seed is refused');
});

test('an external launcher failure names its line and the two-statement fix', () => {
  const fixture = join(scratch, 'external-launcher');
  mkdirSync(join(fixture, 'game', 'web'), { recursive: true });
  mkdirSync(join(fixture, 'tools'), { recursive: true });
  writeFileSync(join(fixture, 'game', 'web', 'pages.mjs'), 'console.log("work");\n');
  writeFileSync(join(fixture, 'tools', 'probe.sh'), '\nbun game/web/pages.mjs\n');
  const { commands, origins } = commandDiscovery(fixture), message = missingGuardMessage(commands, origins);
  assert.match(message, /Bun command entries without the guard: game\/web\/pages\.mjs/);
  assert.match(message, /tools\/probe\.sh:2/);
  assert.match(message, /fix: import .*bun-pin\.mjs.* first, then call assertBunVersion\(\);/);
});

test('every bare Bun starter and printed command names an entry held by the census', () => {
  const commands = new Set(commandedDoors());
  for (const file of ['game/fixtures/plant-life/scripts/art', 'game/fixtures/plant-life/art/art.mjs', 'gpu/device/src/javascript.rs', 'gpu/device/src/bin/frames.rs', 'game/web/build.mjs']) {
    const kind = file.endsWith('.mjs') || file.endsWith('/art') ? 'script' : 'launcher';
    assert(commandsIn(file, kind).some(command => commands.has(command)), `${file} starts no held command`);
  }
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
  for (const file of commandedDoors()) test(file, () => refused(door(['bun', file]), file), 60000);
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
  test('the remedy gives a rerun when installed and the guide when absent', async () => {
    const { assertBunVersion } = await import('../bun-pin.mjs');
    const home = join(scratch, 'home with space'), executable = join(home, `.bun-${PIN}`, 'bin', 'bun'), remedyLog = join(scratch, 'remedy.log');
    mkdirSync(dirname(executable), { recursive: true }); writeFileSync(executable, '#!/bin/sh\nprintf "%s\\n" "$@" > "$REMEDY_LOG"\n'); chmodSync(executable, 0o755);
    let message = '';
    try { assertBunVersion('0.1.0', `bun@${PIN}`, { home, argv: ['door.mjs', 'two words'] }); } catch (error) { message = error.message; }
    assert.match(message, /fix: run "\$HOME\/\.bun-[^/]+\/bin\/bun" 'door\.mjs' 'two words'/);
    const command = /fix: run (.*)$/.exec(message)[1];
    const rerun = Bun.spawnSync(['sh', '-c', command], { env: { ...process.env, HOME: home, REMEDY_LOG: remedyLog }, stderr: 'pipe' });
    assert.equal(rerun.exitCode, 0, rerun.stderr.toString());
    assert.equal(readFileSync(remedyLog, 'utf8'), 'door.mjs\ntwo words\n');
    rmSync(home, { recursive: true, force: true });
    assert.throws(() => assertBunVersion('0.1.0', `bun@${PIN}`, { home, argv: ['door.mjs'] }), /game\/GUIDE\.md.*Pinned Bun.*run this command again/);
  });
});

test('a static import that reads before the guard is refused', () => {
  const read = join(scratch, 'late-read'), helper = join(scratch, 'late-helper.mjs'), command = join(scratch, 'late-command.mjs');
  writeFileSync(read, 'read');
  writeFileSync(helper, `import { readFileSync } from 'node:fs'; readFileSync(${JSON.stringify(read)});`);
  writeFileSync(command, `import ${JSON.stringify(helper)};\nimport { assertBunVersion } from ${JSON.stringify(join(ROOT, 'game/web/bun-pin.mjs'))};\nassertBunVersion();\n`);
  assert.throws(() => refused(door(['bun', command]), 'the late-import seed'), /did work before refusing/);
});

test('Bun file and write, fetch, worker and native loads before the guard are refused', () => {
  const read = join(scratch, 'operation-read'), written = join(scratch, 'operation-write');
  writeFileSync(read, 'read');
  const operations = {
    'Bun.file': `await Bun.file(${JSON.stringify(read)}).text();`,
    'Bun.write': `await Bun.write(${JSON.stringify(written)}, 'write');`,
    fetch: `await fetch('data:text/plain,read').then(response => response.text());`,
    Worker: `const worker = new Worker('data:text/javascript,postMessage(1)'); worker.terminate();`,
    native: `try { process.dlopen({}, ${JSON.stringify(join(scratch, 'missing.node'))}); } catch {}`,
  };
  for (const [name, operation] of Object.entries(operations)) {
    const command = join(scratch, `operation-${name}.mjs`);
    writeFileSync(command, `${operation}\nimport { assertBunVersion } from ${JSON.stringify(join(ROOT, 'game/web/bun-pin.mjs'))};\nassertBunVersion();\n`);
    assert.throws(() => refused(door(['bun', command]), `${name} seed`), /did work before refusing/);
  }
});

test('promise directory changes and a write into the tree before the guard are refused', () => {
  const guard = JSON.stringify(join(ROOT, 'game/web/bun-pin.mjs'));
  const command = (name, operation) => {
    const file = join(scratch, `promise-${name}.mjs`);
    writeFileSync(file, `import { appendFile, mkdir, rm } from 'node:fs/promises';\n${operation}\nimport { assertBunVersion } from ${guard};\nassertBunVersion();\n`);
    return file;
  };
  const mkdir = command('mkdir', 'await mkdir(process.env.SEED_PATH);');
  assert.throws(() => refused(door(['bun', mkdir], { prepare: ({ temp }) => ({ SEED_PATH: join(temp, 'made') }) }), 'promise mkdir seed'), /did work before refusing/);

  const remove = command('rm', 'await rm(process.env.SEED_PATH);');
  assert.throws(() => refused(door(['bun', remove], { prepare: ({ home }) => { const made = join(home, 'made'); writeFileSync(made, 'made'); return { SEED_PATH: made }; } }), 'promise rm seed'), /did work before refusing/);

  const treePath = join(ROOT, '.bun-pin-write-seed');
  rmSync(treePath, { force: true });
  try {
    const tree = command('tree', "await appendFile(process.env.SEED_PATH, 'made');");
    assert.throws(() => refused(door(['bun', tree], { env: { SEED_PATH: treePath } }), 'tree write seed'), /did work before refusing/);
  } finally {
    rmSync(treePath, { force: true });
  }
});

// Seeds: each performs a door's old behaviour, a guard after the work or none, and is refused by the door's check.
const unguarded = text => text
  .replace(/^const \{ assertBunVersion \} = await import\('\.\.\/\.\.\/\.\.\/web\/bun-pin\.mjs'\);\nassertBunVersion\(\);\n/m, '')
  .replace(/^const \{ assertBunVersion \} = await import\('\.\.\/\.\.\/\.\.\/web\/bun-pin\.mjs'\)\.catch\(\(\) =>\n  import\(`\$\{process\.cwd\(\)\}\/\.\.\/\.\.\/web\/bun-pin\.mjs`\),\n\);\nassertBunVersion\(\);\n/m, '')
  .replace(/^ *assertBunVersion\(\);\n/m, '');
describe('a guard that runs after the work is refused', () => {
  test("Plant Life's build checking the pin after an unguarded make has written its art", () => {
    const out = join(scratch, 'seeded-plant-life'); mkdirSync(out);
    const pin = copied('game/fixtures/plant-life/art/pin.mjs', unguarded);
    const build = copied('game/fixtures/plant-life/build.mjs', text => text.replace(/^assertBunVersion\(\);\n(make\(.*\);)$/m, '$1\nassertBunVersion();')
      .replace(/from '[^']*\/art\/pin\.mjs'/, `from '${pin}'`).replace("join(import.meta.dir, 'assets/art')", JSON.stringify(out)));
    assert.throws(() => refused(door(['bun', build]), 'the seeded build'), /did work before refusing/);
  });
  test("the art's make checking the pin after it clears its directory", () => {
    const pin = copied('game/fixtures/plant-life/art/pin.mjs', text => text.replace(/(export function make\(dir\) \{\n)( *assertBunVersion\(\);\n)( *rmSync.*\n)/, '$1$3$2'));
    assert.throws(() => artDoor(pin), /did work before refusing/);
  });
  test('the art generator without its guard', () => {
    const art = copied('game/fixtures/plant-life/art/art.mjs', text => unguarded(text)
      .replace('../../../../tools/browser/png.mjs', join(ROOT, 'tools/browser/png.mjs')));
    writeFileSync(join(scratch, 'crops.json'), readFileSync(join(ROOT, 'game/fixtures/plant-life/art/crops.json')));
    writeFileSync(join(scratch, 'kit.mjs'), readFileSync(join(ROOT, 'game/fixtures/plant-life/art/kit.mjs')));
    assert.throws(() => artDoor(art), /did work before refusing/);
  }, 60000);
});
