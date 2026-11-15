// Source inventory for JS build receipts and freshness checks.
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { basename, dirname, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import { compilerSet } from '../web-js/module.mjs';
import { developmentBuildEnv } from '../../tools/browser/app.mjs';
import { RustMissing, WEB_CRATES, rustMissing, setMetadata } from '../../tools/browser/tools.mjs';
import { cargoInputPaths, compilerPaths } from '../../tools/browser/cargo-dep-info.mjs';

const SDK_ROOT = fileURLToPath(new URL('../..', import.meta.url));
const metadataCache = new Map();
const digest = path => { try { return createHash('sha256').update(readFileSync(path)).digest('hex'); } catch { return null; } };
function webMetadata(workspace) {
  const cached = metadataCache.get(workspace);
  if (cached && cached.inputs.every(([path, bytes]) => digest(path) === bytes)) return cached.metadata;
  const result = spawnSync('cargo', ['metadata', '--locked', '--offline', '--format-version', '1'], {
    cwd: workspace, env: developmentBuildEnv(), encoding: 'utf8', maxBuffer: 128 << 20,
  });
  if (result.error || result.status !== 0) throw new Error(`web build: cargo metadata in ${workspace}: ${result.stderr || result.error?.message}`);
  const metadata = JSON.parse(result.stdout);
  const paths = ['Cargo.toml', 'Cargo.lock', '.cargo/config.toml', '.cargo/config'].map(file => resolve(workspace, file));
  paths.push(...metadata.packages.filter(pkg => !pkg.source).map(pkg => pkg.manifest_path));
  metadataCache.set(workspace, { metadata, inputs: [...new Set(paths)].map(path => [path, digest(path)]) });
  return metadata;
}

/** Source roots of the tools and artifacts this build consumes. A JS-only app needs no Cargo workspace (LLP 1153 D2.1). */
export function webSourceRoots(app, js, render = 'rust') {
  const roots = new Set([resolve(SDK_ROOT, 'tools/browser')]), files = new Set();
  const workspaces = [];
  const closure = (metadata, names) => {
    const packages = new Map(metadata.packages.map(pkg => [pkg.id, pkg]));
    const nodes = new Map(metadata.resolve.nodes.map(node => [node.id, node]));
    const pending = names.map(name => {
      const pkg = metadata.packages.find(pkg => pkg.name === name);
      if (!pkg) throw new Error(`web build: Cargo has no ${name} package`);
      return pkg.id;
    }), seen = new Set();
    const local = [];
    while (pending.length) {
      const id = pending.pop(); if (seen.has(id)) continue; seen.add(id);
      const pkg = packages.get(id);
      if (!pkg.source) local.push(pkg);
      if (!pkg.source && !dirname(pkg.manifest_path).startsWith(resolve(app.dir, '.shells') + sep)) roots.add(dirname(pkg.manifest_path));
      for (const dep of nodes.get(id)?.deps ?? []) if (dep.dep_kinds.some(kind => kind.kind !== 'dev')) pending.push(dep.pkg);
    }
    for (const name of ['Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', '.cargo/config.toml', '.cargo/config']) files.add(resolve(metadata.workspace_root, name));
    workspaces.push({ metadata, packages: local });
  };
  // The compiler and the leaves from a tool set: its record of Cargo's answer, and Cargo is not asked (LLP 1174 D5).
  const set = js ? compilerSet() : null, recorded = set && setMetadata(set);
  // Without Rust only a set answers what Cargo would: said as that, not as `cargo metadata` failing (LLP 1174 D5).
  if (js && !set && rustMissing()) throw new RustMissing('exact-web-js');
  closure(recorded ?? webMetadata(SDK_ROOT), WEB_CRATES);
  const names = [], build = resolve(app.dir, 'web/build.rs');
  const authored = existsSync(build) && !/^\s*fn main\(\)\s*\{\s*exact_js_bake::build\w*\(/m.test(readFileSync(build, 'utf8'));
  if (app.crate) {
    if (!js || authored) names.push(app.crate('web'));
    if (app.manifest.rust?.module?.package) names.push(app.manifest.rust.module.package);
    const at = (!js || render === 'rust') && ['linux', 'web'].find(dir => existsSync(resolve(app.dir, dir, 'src/bin', `${app.name ?? app.crate('web').replace(/-web$/, '')}-render.rs`)));
    if (at) names.push(app.crate(at));
  }
  if (names.length) {
    closure(webMetadata(app.workspace), names);
  }
  // Package scans find new sources; Cargo's records also name includes and watches outside the package.
  const targets = [...new Set([app.target, process.env.CARGO_TARGET_DIR, process.env.CARGO_BUILD_BUILD_DIR,
    ...workspaces.flatMap(({ metadata }) => [metadata.target_directory, metadata.build_directory]), resolve(SDK_ROOT, 'target')].filter(Boolean).map(path => resolve(path)))];
  const sourceBases = [app.dir, ...workspaces.map(({ metadata }) => metadata.workspace_root)];
  const under = (dir, path) => path === dir || path.startsWith(dir + sep);
  const generated = path => targets.some(target => under(target, path) && !sourceBases.some(base => base.length > target.length && under(base, path)))
    || path.startsWith(resolve(app.dir, '.shells') + sep);
  const add = (path, watch = false) => {
    if (generated(path)) return;
    const info = statSync(path, { throwIfNoEntry: false }), directory = info?.isDirectory();
    if (directory || (watch && !info)) roots.add(path);
    if (!directory) files.add(path);
  };
  // What the set's products were built from beyond their crates' directories: includes and build-script watches.
  // (A source build finds the same in the target directory's dep-info, the Contract compiler's and the filesystem
  // helper's included.)
  if (recorded) for (const product of Object.values(set.manifest.products)) for (const [file] of product.inputs) add(resolve(SDK_ROOT, file), true);
  const targetsOf = workspaces.flatMap(({ packages }) => packages.flatMap(pkg => pkg.targets ?? []));
  const sources = new Set(targetsOf.map(target => resolve(target.src_path)));
  // rustc names a target's dep-info after its crate (`<crate>-<hash>.d`, `lib<crate>.d`, `<crate>.d`), so the
  // rest of a large target directory is never read.
  const crates = new Set(targetsOf.map(target => target.name.replace(/-/g, '_')));
  const ours = file => { const stem = file.slice(0, -2).replace(/-[0-9a-f]{16}$/, ''); return crates.has(stem) || (stem.startsWith('lib') && crates.has(stem.slice(3))); };
  const scan = dir => {
    for (const entry of existsSync(dir) ? readdirSync(dir, { withFileTypes: true }) : []) {
      const path = resolve(dir, entry.name);
      if (entry.isDirectory()) {
        if (!/^(\..*|incremental|node_modules|artifacts)$/.test(entry.name)) scan(path);
      } else if (entry.name.endsWith('.d')) {
        if (!ours(entry.name)) continue;
        const text = readFileSync(path, 'utf8');
        if (!text.includes(': ')) continue;
        for (const { metadata } of workspaces) {
          const paths = compilerPaths(text, metadata.workspace_root);
          if (!sources.has(paths[0])) continue;
          // Registry inputs belong to their locked packages, not this checkout's source receipt.
          for (const input of paths) if (!/[/\\](registry|git)[/\\](src|checkouts)[/\\]/.test(input)) add(input);
          break;
        }
      } else if ((entry.name === 'output' && basename(dirname(dir)) === 'build')
        || (entry.name === 'stdout' && basename(dir) === 'run' && basename(dirname(dirname(dirname(dir)))) === 'build')) {
        const name = entry.name === 'output' ? basename(dir).replace(/-[a-f0-9]+$/, '') : basename(dirname(dirname(dir)));
        for (const { packages } of workspaces) {
          const pkg = packages.find(pkg => pkg.name === name);
          if (pkg) for (const input of cargoInputPaths(readFileSync(path, 'utf8'), dirname(pkg.manifest_path))) add(input, true);
        }
      } else if (entry.name.endsWith('.json') && basename(dir) === 'kept') {
        const kept = JSON.parse(readFileSync(path, 'utf8'));
        if (kept.entry && existsSync(resolve(kept.entry, 'inputs.json'))) {
          const record = JSON.parse(readFileSync(resolve(kept.entry, 'inputs.json'), 'utf8'));
          for (const [input] of record.files) add(resolve(SDK_ROOT, input), true);
        }
      }
    }
  };
  for (const target of targets) scan(target);
  return [...roots, ...[...files].map(file => ({ file }))];
}
