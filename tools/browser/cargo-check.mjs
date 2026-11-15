import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";

import { spawnSync } from "node:child_process";

import { homedir } from "node:os";

import { createHash } from "node:crypto";

import { withHostDeployment } from "./filesystem.mjs";

import { delimiter, dirname, relative, resolve, sep } from "node:path";

import process from "node:process";

/** Add rustup's tools when a non-interactive shell omitted them from PATH. */
export function cargoOnPath(env = process.env, home = homedir()) {
  const dirs = (env.PATH ?? '').split(delimiter).filter(Boolean);
  if (dirs.some(dir => existsSync(resolve(dir, 'cargo')))) return true;
  const rustup = resolve(env.CARGO_HOME ?? resolve(home, '.cargo'), 'bin');
  if (!existsSync(resolve(rustup, 'cargo'))) return false;
  env.PATH = [rustup, ...dirs].join(delimiter);
  return true;
}

/** Every Cargo process Exact starts refuses implicit Hermes acquisition. */
export function cargoEnvironment(env = process.env) { return withHostDeployment({ ...env, HERMES_LEAN_SYS_OFFLINE: '1' }); }

/** The web artifacts' toolchain (LLP 1047 §6, §10): a pinned nightly builds
 * std for size, and a panic aborts without its message or location. The web
 * shows neither: wasm32-unknown-unknown has no panic output and the glue
 * reads no trap. Everything else builds with rust-toolchain.toml's stable. */
export const WEB_TOOLCHAIN = 'nightly-2026-08-21';

export const WEB_STD = ['-Zbuild-std=std,panic_abort', '-Zbuild-std-features=optimize_for_size'];

// Deprecation is stable's to judge (the six checks' clippy): the nightly
// deprecates names, like `fetch_update`, before stable has their successors.
export const WEB_RUSTFLAGS = ['-Zunstable-options', '-Cpanic=immediate-abort', '-Zlocation-detail=none', '-Adeprecated'];

export const WEB_SIZE = [...WEB_STD, ...WEB_RUSTFLAGS].join(' ');

/** The environment for a web build, refusing a machine without the toolchain
 * or its std sources (Cargo builds offline, so std's dependencies too). A
 * build that links wasm on a Mac also needs llvm-tools: this nightly's
 * `rust-lld` loads `libLLVM.dylib` from `rustlib/<host>/lib/`. */
export function webToolchainEnv(env, { linksWasm = false } = {}) {
  const printed = spawnSync('rustc', ['--print', 'sysroot', '--print', 'host-tuple'], { env: { ...env, RUSTUP_TOOLCHAIN: WEB_TOOLCHAIN }, encoding: 'utf8' });
  const [sysroot, host = ''] = printed.status === 0 ? printed.stdout.trim().split('\n') : [];
  const needs = ['lib/rustlib/src/rust/library/Cargo.lock', ...(linksWasm && host.endsWith('-apple-darwin') ? [`lib/rustlib/${host}/lib/libLLVM.dylib`] : [])];
  if (!sysroot || !needs.every(path => existsSync(resolve(sysroot, path)))) throw new Error(
    `the web artifact builds with ${WEB_TOOLCHAIN}, its std sources and llvm-tools (LLP 1047):\n` +
    `  rustup toolchain install ${WEB_TOOLCHAIN} --profile minimal --component rust-src --component llvm-tools\n` +
    `  cargo +${WEB_TOOLCHAIN} fetch --manifest-path "$(rustc +${WEB_TOOLCHAIN} --print sysroot)/lib/rustlib/src/rust/library/Cargo.toml"`);
  // `-Zbuild-std` builds std offline, so std's own locked sources must be in
  // Cargo's cache. A successful preparation belongs to that cache and sysroot.
  const library = resolve(sysroot, 'lib/rustlib/src/rust/library');
  const home = (process.platform === 'win32' ? env.USERPROFILE : env.HOME) || homedir();
  const cargoHome = resolve(env.CARGO_HOME || resolve(home, '.cargo'));
  const marker = resolve(cargoHome, '.exact', 'web-std', createHash('sha256').update(library).digest('hex'));
  if (!existsSync(marker)) {
    const offline = spawnSync('cargo', ['metadata', '--offline', '--locked', '--format-version', '1', '--manifest-path', resolve(library, 'Cargo.toml')], { env: cargoEnvironment({ ...env, RUSTUP_TOOLCHAIN: WEB_TOOLCHAIN }), encoding: 'utf8', maxBuffer: 1 << 26 });
    let ready = offline.status === 0;
    if (!ready) {
      console.error(`${WEB_TOOLCHAIN}: std's sources are not fetched; fetching them once (cargo fetch --manifest-path …/library/Cargo.toml)`);
      ready = spawnSync('cargo', ['fetch', '--locked', '--manifest-path', resolve(library, 'Cargo.toml')], { env: cargoEnvironment({ ...env, RUSTUP_TOOLCHAIN: WEB_TOOLCHAIN }), stdio: ['ignore', 'inherit', 'inherit'] }).status === 0;
    }
    if (ready) {
      try {
        mkdirSync(dirname(marker), { recursive: true });
        writeFileSync(marker, '');
      } catch { /* a read-only Cargo home checks again next time */ }
    }
  }
  return cargoEnvironment({ ...env, RUSTUP_TOOLCHAIN: WEB_TOOLCHAIN, EXACT_WEB_SIZE: WEB_SIZE });
}

const readToml = (path) => { try { return Bun.TOML.parse(readFileSync(path, 'utf8')); } catch { return null; } };

/** The host crates an app writes beside app.json: each one only its host's build reads. */
export const HOST_CRATES = ['apple', 'ios', 'macos', 'linux', 'web', 'windows', 'android'];

/** The crates an app writes beside app.json. */
export const APP_CRATES = [...HOST_CRATES, 'data', 'gpu'];

/** Whether the workspace at `root` owns the package at `path`, as Cargo reads it: a `members` glob names it, or a
 * member depends on it by a path under the root (Cargo's automatic membership), and `exclude` (a prefix or a glob)
 * does not name it. Read from the files alone. */
function owns(root, workspace, path) {
  const under = (p) => { const rel = relative(root, p).split(sep).join('/'); return rel && !rel.startsWith('..') ? rel : null; };
  const excluded = (rel) => (workspace.exclude ?? []).some(pattern => { const prefix = pattern.replace(/\/+$/, ''); return rel === prefix || rel.startsWith(prefix + '/') || new Bun.Glob(prefix).match(rel); });
  const rel = under(path);
  if (!rel || excluded(rel)) return false;
  if ((workspace.members ?? []).some(pattern => new Bun.Glob(pattern.replace(/\/+$/, '')).match(rel))) return true;
  // The members' path dependencies under the root, transitively, each a member unless excluded.
  const seen = new Set(), queue = (workspace.members ?? []).flatMap(pattern => [...new Bun.Glob(`${pattern.replace(/\/+$/, '')}/Cargo.toml`).scanSync({ cwd: root, absolute: true, onlyFiles: true })].map(dirname));
  while (queue.length) {
    const member = queue.shift();
    if (seen.has(member)) continue;
    seen.add(member);
    const manifest = readToml(resolve(member, 'Cargo.toml'));
    // Its three dependency tables, each target's three, and a dependency inherited from the workspace's table.
    const tables = [manifest, ...Object.values(manifest?.target ?? {})].flatMap(t => ['dependencies', 'dev-dependencies', 'build-dependencies'].map(k => t?.[k] ?? {}));
    for (const table of tables) {
      for (const [name, spec] of Object.entries(table)) {
        const dep = spec?.workspace === true ? { ...workspace.dependencies?.[name], from: root } : { ...spec, from: member };
        if (!dep?.path) continue;
        const at = resolve(dep.from, dep.path), depRel = under(at);
        if (!depRel || excluded(depRel)) continue;
        if (at === path) return true;
        queue.push(at);
      }
    }
  }
  return false;
}

/** The authored Cargo workspace an app builds in, read from the files alone (no `cargo locate-project`: a web verb runs
 * no Cargo, LLP 1153 D2.1), as Cargo would find it: the app's own `Cargo.toml` when it declares `[workspace]`; the
 * workspace a package names (`package.workspace`, the app's or a crate's beside app.json); else the nearest enclosing
 * workspace whose `members` own the app or one of its crates; else the app itself, a root of its own package or
 * crates. `null` when the app authored no Cargo manifest at all: its workspace is generated (tools/browser/app-shells.mjs).
 * An enclosing workspace that does not list the app (another repository the app sits in) is not the app's. */
export function authoredWorkspace(dir) {
  const own = readToml(resolve(dir, 'Cargo.toml'));
  if (own?.workspace !== undefined) return dir;
  if (own?.package?.workspace) return resolve(dir, own.package.workspace);
  const crates = APP_CRATES.map(kind => resolve(dir, kind)).filter(crate => existsSync(resolve(crate, 'Cargo.toml')));
  for (const crate of crates) { const declared = readToml(resolve(crate, 'Cargo.toml'))?.package?.workspace; if (declared) return resolve(crate, declared); }
  if (!own && !crates.length) return null;
  for (let at = dirname(dir); at !== dirname(at); at = dirname(at)) {
    const workspace = readToml(resolve(at, 'Cargo.toml'))?.workspace;
    if (workspace && [dir, ...crates].some(path => owns(at, workspace, path))) return at;
  }
  return dir;
}

/** The Cargo configuration files a build in `cwd` reads, lowest precedence first: `$CARGO_HOME`'s, then each `.cargo/`
 * from the root down to `cwd`, `config` before `config.toml` in each
 * (https://doc.rust-lang.org/cargo/reference/config.html#hierarchical-structure). Each `{ path, configuration }`;
 * an invalid one is refused, saying it could not `purpose`. */
function cargoConfigurations(cwd, env, purpose) {
  const directories = [];
  for (let at = resolve(cwd); ; at = dirname(at)) {
    directories.push(at);
    if (at === dirname(at)) break;
  }
  const home = env.CARGO_HOME ?? resolve(homedir(), '.cargo');
  return [...new Set([home, ...directories.reverse().map(at => resolve(at, '.cargo'))])].flatMap(directory => {
    const path = ['config', 'config.toml'].map(name => resolve(directory, name)).find(existsSync);
    if (!path) return [];
    try { return [{ path, configuration: Bun.TOML.parse(readFileSync(path, 'utf8')) }]; }
    catch { throw new Error(`Cannot ${purpose} because Cargo configuration ${path} is unreadable or invalid. Fix its TOML before building.`); }
  });
}

/** The `--config` that gives `target` the rustflags `flags` beside those its Cargo configuration gives it. A TOML array
 * keeps an argument with a space whole, and Cargo appends it to a configured array. Cargo refuses to merge an array
 * into a configured string ("expected string, but found array"), so over a string the flags are one string, the
 * configured flags first, which replaces it; a flag with a space cannot join one. */
export function targetRustflags(target, flags, { cwd = process.cwd(), env = process.env } = {}) {
  const configured = cargoConfigurations(cwd, env, `pass ${target}'s rustflags`).findLast(({ configuration }) => configuration.target?.[target]?.rustflags !== undefined);
  const value = configured?.configuration.target[target].rustflags;
  if (typeof value !== 'string') return ['--config', `target.${target}.rustflags=${JSON.stringify(flags)}`];
  const spaced = flags.find(flag => /\s/.test(flag));
  if (spaced) throw new Error(`${configured.path}: [target.${target}] rustflags is a string, which Cargo splits at whitespace, so the build cannot add ${spaced} to it; write it as an array, rustflags = ${JSON.stringify(value.trim().split(/\s+/).filter(Boolean))}`);
  return ['--config', `target.${target}.rustflags=${JSON.stringify([value.trim(), ...flags].filter(Boolean).join(' '))}`];
}
