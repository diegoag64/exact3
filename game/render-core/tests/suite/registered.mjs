import { assertBunVersion } from '../../../web/bun-pin.mjs';
assertBunVersion();
// The pinned test harness reports each test's source, including tests in nested modules.
import assert from 'node:assert/strict';
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { basename, dirname, extname, join, relative, resolve } from 'node:path';
import { execFileSync } from 'node:child_process';

const packageDir = process.cwd();
const tests = join(packageDir, 'tests');
const manifest = Bun.TOML.parse(readFileSync('Cargo.toml', 'utf8'));
const suite = process.argv[2];
const deps = dirname(suite);
const fingerprints = join(deps, '..', '.fingerprint');
const library = manifest.package.name.replaceAll('-', '_');

function listing(exe) {
  const output = execFileSync(exe, ['--list', '-Z', 'unstable-options', '--format', 'json'], {
    encoding: 'utf8', env: { ...process.env, RUSTC_BOOTSTRAP: '1' },
  });
  return output.trim().split('\n').map(line => JSON.parse(line)).filter(row => row.type === 'test')
    .map(row => ({ name: row.name, file: relative(tests, resolve(packageDir, '..', row.source_path)) }));
}

// A dependency directory can contain several packages' targets of the same name and several
// builds of this package. Match the running suite's Cargo build before opening a sibling.
const prefix = manifest.package.name + '-';
const extension = extname(suite);
const suiteHash = basename(suite, extension).split('-').at(-1);
const stamp = path => JSON.parse(readFileSync(path, 'utf8'));
const build = stamp(join(fingerprints, prefix + suiteHash, 'test-integration-test-suite.json'));
const candidates = readdirSync(fingerprints).filter(name => name.startsWith(prefix));
function siblings(name, lib = false) {
  const kind = lib ? 'lib' : 'integration-test';
  const programs = [];
  for (const dir of candidates) {
    const path = join(fingerprints, dir, `test-${kind}-${name}.json`);
    if (!existsSync(path)) continue;
    const other = stamp(path);
    const fields = ['rustc', 'profile', 'features', 'rustflags', 'config', 'compile_kind'];
    if (!fields.every(key => JSON.stringify(other[key]) === JSON.stringify(build[key]))) continue;
    const dependencies = build.deps.filter(dep => !lib || dep[1] !== library);
    if (JSON.stringify(dependencies) !== JSON.stringify(other.deps)) continue;
    const exe = join(deps, name + '-' + dir.slice(prefix.length) + extension);
    if (existsSync(exe)) programs.push(exe);
  }
  assert.equal(programs.length, 1, `build the development programs together with cargo test -p ${manifest.package.name} --tests to list ${name}`);
  return programs[0];
}

function sources(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap(entry => {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) return sources(path);
    if (extname(path) !== '.rs') return [];
    const file = relative(tests, path);
    const hasTest = /^\s*#\[test\]\s*$/m.test(readFileSync(path, 'utf8'));
    return hasTest || dirname(file) === '.' || entry.name === 'main.rs' ? [[file, hasTest]] : [];
  });
}

const suiteSource = readFileSync('tests/suite.rs', 'utf8');
const modules = new Map([...suiteSource.matchAll(/#\[path = "([^"]+)"\]\s*mod (\w+);/g)]
  .map(([, file, name]) => [name, file]));

function missing(files, suiteRows, libraryRows, targets) {
  const registered = new Set(libraryRows.map(row => row.file));
  for (const { name, file } of suiteRows) {
    const module = name.split('::')[0];
    if (dirname(file) !== '.' || file === 'suite.rs' || file === module + '.rs') registered.add(file);
    // A suite module can supply all its tests through child modules.
    const parent = modules.get(module);
    if (parent && files.get(parent) === false) registered.add(parent);
  }
  const empty = new Set();
  for (const { file, rows } of targets) {
    if (files.get(file) && rows.some(row => row.file === file)) {
      for (const row of rows) registered.add(row.file);
    } else {
      empty.add(file);
    }
  }
  return [...files.keys()].filter(file => empty.has(file) || !registered.has(file)).sort();
}

const files = new Map(sources(tests));
const suiteRows = listing(suite);
const libraryRows = listing(siblings(library, true));
const targets = manifest.test.filter(target => target.name !== 'suite').map(target => {
  const file = relative(tests, resolve(target.path));
  const exe = siblings(target.name);
  assert(statSync(exe).mtimeMs >= statSync(target.path).mtimeMs, `rebuild ${target.name} with cargo test -p ${manifest.package.name} --tests`);
  return { file, rows: listing(exe) };
});
const check = (f = files, s = suiteRows, t = targets) => missing(f, s, libraryRows, t);
assert.deepEqual(check(), [], 'register each missing source in its development test program');

const [module, redirected, standalone] = manifest.package.name === 'exact-game-3d'
  ? ['light', 'glossy', 'models.rs']
  : ['arena', 'asset_geometry', 'measure.rs'];
const omitted = suiteRows.filter(row => !row.name.startsWith(module + '::'));
assert.deepEqual(check(files, omitted), [module + '.rs']);
const wrong = suiteRows.map(row => row.name.startsWith(redirected + '::') ? { ...row, file: module + '.rs' } : row);
assert.deepEqual(check(files, wrong), [redirected + '.rs']);
const nested = new Map(files).set('nested/omitted.rs', true);
const child = { name: module + '::child::works', file: 'nested/omitted.rs' };
assert.deepEqual(check(nested, [...suiteRows, child]), []);
assert.deepEqual(check(nested), ['nested/omitted.rs']);
const undeclared = new Map(files).set('registered.rs', false).set('undeclared.rs', false);
assert.deepEqual(check(undeclared), ['registered.rs', 'undeclared.rs']);
assert.deepEqual(check(new Map(files).set(standalone, false)), [standalone]);
const emptied = targets.map(target => target.file === standalone ? { ...target, rows: [] } : target);
assert.deepEqual(check(files, suiteRows, emptied), [standalone]);
