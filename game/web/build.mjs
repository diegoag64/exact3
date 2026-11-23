import assert from 'node:assert/strict';
import { copyFile, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { resolve, extname } from 'node:path';
import { homedir } from 'node:os';
import { brotliCompressSync, gzipSync } from 'node:zlib';
import { execFileSync } from 'node:child_process';
import { rolldown } from 'rolldown';
import { minifySync } from 'rolldown/utils';
import { inspectWasm } from '../../gpu/ring/tests/wasm-bytes.mjs';

const DEFAULT_DIST = resolve(process.env.GAME_WEB_DIST ?? 'game/web/dist');
/** The web delivery's compiler (LLP 1183 D12): a pinned nightly, std rebuilt for size, panics that abort at once. */
export const NIGHTLY = 'nightly-2026-08-21';
export const NIGHTLY_CARGO = ['-Zbuild-std=std,panic_abort', '-Zbuild-std-features=optimize_for_size'];
export const NIGHTLY_RUSTC = ['-Zunstable-options', '-Cpanic=immediate-abort', '-Zlocation-detail=none'];
export const CEILING = 160 * 1024;
// A 2D game that links the capability crates (colliders, the walk, steering, the spatial
// index): the design's second tier, 220 KiB. Its record is what holds it day to day.
export const LANTERN_CEILING = 220 * 1024;
const GAMES = {
  drift: { pkg: 'exact-game-web-fixture', wasm: 'exact_game_web_fixture', dist: 'game/web/dist', ceiling: CEILING, recordKind: tc => tc.kind, namesHeld: tc => tc.nightly ? namesHeld : namesHeldStable, allowances: () => ({}), title: 'Drift', shaders: 'WGSL strings and palette in fixture.wasm; the atlas is generated at startup' },
  'lantern-field': { pkg: 'exact-game-lantern-field', wasm: 'exact_game_lantern_field', dist: 'game/fixtures/lantern-field/web/dist', ceiling: LANTERN_CEILING, recordKind: tc => tc.kind && (tc.nightly ? 'lantern-field' : 'lantern-field-stable'), namesHeld: tc => tc.nightly ? lanternNamesHeld : lanternNamesHeldStable, allowances: tc => SPATIAL_ALLOWANCES[tc.kind], title: 'Lantern Field', shaders: 'WGSL strings, shapes, numbers and palette in fixture.wasm; the atlas is generated at startup' },
};
export function selectGame(argv) {
  const at = argv.indexOf('--game'), name = at >= 0 ? argv[at + 1] : 'drift';
  if (name in GAMES) return { name, ...GAMES[name] };
  throw Error(`unknown game ${JSON.stringify(name ?? '')}; fix: pass --game drift or --game lantern-field`);
}
const named = 'fix: pass --toolchain stable or --toolchain nightly-YYYY-MM-DD, or set EXACT_GAME_WEB_TOOLCHAIN to one';
/** `--toolchain` wins over the environment, set or empty; `stable` is rust-toolchain.toml's pin, built with no rebuilt library. */
export function selectToolchain(argv, env) {
  const at = argv.indexOf('--toolchain');
  const name = at >= 0 ? argv[at + 1] : 'EXACT_GAME_WEB_TOOLCHAIN' in env ? env.EXACT_GAME_WEB_TOOLCHAIN : NIGHTLY;
  if (name === 'stable') return { name, nightly: false, kind: 'stable' };
  if (/^nightly(-\d{4}-\d{2}-\d{2})?$/.test(name ?? '')) return { name, nightly: true, kind: 'nightly' };
  throw Error(`toolchain ${JSON.stringify(name ?? '')} is neither stable nor a nightly; ${named}`);
}
/** The build's commands' environments: native ones on the pinned stable compiler whatever RUSTUP_TOOLCHAIN says, the wasm on the selected one. */
export function toolchainEnv(toolchain, env) {
  const { RUSTUP_TOOLCHAIN: _, ...native } = env;
  return { native, wasm: toolchain.nightly ? { ...native, RUSTUP_TOOLCHAIN: toolchain.name } : native };
}
/** A seed names a seeded failure the browser check knows. */
export function assertSeed(seed, known) {
  assert(known.includes(seed), `--seed ${JSON.stringify(seed ?? '')} names no seeded failure; fix: name one of ${known.join(', ')}`);
}
/** The three places that name the pinned nightly agree: this build, the Miri unit and the root web build. */
export function assertToolchainsAgree(miriUnit, cargoCheck) {
  const miri = miriUnit.match(/rustup run (nightly-[\d-]+) /)?.[1], web = cargoCheck.match(/WEB_TOOLCHAIN = '([^']+)'/)?.[1];
  assert.deepEqual({ miri, web }, { miri: NIGHTLY, web: NIGHTLY }, `the pinned nightly differs; fix: name ${NIGHTLY} in all three, or move all three together`);
}
const RECORD = 'game/web/bytes-recorded.json';
/** A toolchain kind's row of the record: refused when absent, naming the row to add, or malformed. */
export function recordedRow(records, kind, bytes) {
  const row = records[kind];
  assert(row, `${RECORD} has no "${kind}" row; fix: add "${kind}": {"total": ${bytes}, "grow": []}`);
  assert(Number.isInteger(row.total) && row.total > 0 && Array.isArray(row.grow), `the ${kind} row of ${RECORD} needs a positive integer total and a grow list`);
  for (const g of row.grow) assert(Number.isInteger(g.bytes) && g.bytes > 0 && typeof g.for === 'string' && g.for.trim(), `a ${kind} grow entry needs a positive integer of bytes and a sentence: ${JSON.stringify(g)}`);
  return row;
}
/**
 * The total under brotli only falls, and is under the ceiling once its record is; a grow entry
 * names what added bytes buy. Brotli, because its bytes are the same on every Bun: gzip's
 * depend on the zlib a Bun is built with (one wasm read 194,966 and 196,414 bytes on two
 * versions), so gzip is printed and never asserted. One source builds to bytes that differ
 * by about a hundred from one checkout directory to the next (the compiler's symbol hashes
 * take the path in), so a build may read up to `SLACK` over its record.
 */
export const SLACK = 512;
export function assertRecorded(bytes, row, kind, ceiling = CEILING) {
  const limit = row.total + row.grow.reduce((n, g) => n + g.bytes, 0);
  assert(bytes <= limit + SLACK, `the ${kind} delivery is ${bytes} bytes under brotli, ${bytes - limit} over its record of ${limit} (${SLACK} are allowed for where the tree is checked out); fix: remove the bytes, or add {"bytes": ${bytes - limit}, "for": "what they buy"} to ${kind}.grow in ${RECORD}`);
  assert(bytes >= limit - 1024, `the ${kind} delivery is ${bytes} bytes under brotli, ${limit - bytes} under its record of ${limit}; fix: write "total": ${bytes}, "grow": [] for ${kind} in ${RECORD}`);
  if (row.total <= ceiling) assert(bytes <= ceiling, `the ${kind} delivery is ${bytes} bytes under brotli, over the ceiling of ${ceiling}; fix: remove the bytes`);
}
export const deliveryRefusalMarkers = [
  ['unsupported save version', "the save's format is version"],
  ['bad argument', 'encode game arguments'],
  ['past tick input', 'stamp it with a tick that has not run'],
  ['draw beyond geometry', 'draw a range inside the geometry registered'],
  ['geometry vertices', 'pass whole vertices of the layout'],
  ['integer atlas refusal', 'pass four bytes a pixel'],
  ['float radius refusal', 'must be positive'],
  ['collide shear refusal', "scale a collider's chain"],
  ['kinematic pairs refusal', 'raise `Limits::PAIRS`'],
  ['steer rotation refusal', 'normalize the rotation before steering'],
  ['camera bounds refusal', 'bounds require camera rotation'],
  ['lantern field scale refusal', 'use 1 for the normal field'],
];
export function assertNoRefusalSentences(wasm, markers = deliveryRefusalMarkers) {
  const found = markers.filter(([, text]) => wasm.includes(Buffer.from(text))).map(([name]) => name);
  assert.deepEqual(found, [], `delivery wasm retains refusal sentences: ${found.join(', ')}`);
}
// Names a delivery still holds until their owners change: shapes written by hand in
// exact-game-math and exact-game-store, core's sentence that names `Args`, looks a
// producer declares by `type_name`, and steer's `"mover WorldPose"` refusal argument.
// Stable deliveries additionally retain panic-message type names; each list only falls.
export const namesHeld = ['Args', 'Entity', 'Mesh', 'PartTint', 'Pose', 'Quat', 'Sprite', 'Tint', 'Vec2', 'Vec3'];
export const namesHeldStable = ['Args', 'Arguments', 'Body', 'Drifter', 'Entity', 'InHierarchy', 'Mesh', 'PartTint', 'Pose', 'Quat', 'Reach', 'Receipt', 'Shape', 'Sprite', 'Tint', 'Transform', 'Vec2', 'Vec3', 'Wind', 'WorldMatrix', 'WorldPose'];
export const lanternNamesHeld = ['Args', 'Entity', 'Number', 'Pose', 'Quat', 'Shape', 'Sprite', 'Vec2', 'Vec3', 'WorldPose'];
export const lanternNamesHeldStable = ['Args', 'Entity', 'InHierarchy', 'Keeper', 'Lantern', 'Moth', 'None', 'Number', 'Pose', 'Quat', 'Round', 'Shape', 'Sprite', 'Transform', 'Vec2', 'Vec3', 'WorldMatrix', 'WorldPose'];
/** A delivery holds none of the names the sidecar owns but those listed, and each listed one until it goes. */
export function assertNoNames(wasm, names, held = namesHeld) {
  const found = [...new Set(Object.values(names))].filter(name => name.length >= 4 && wasm.includes(Buffer.from(name))).sort();
  assert.deepEqual(found, held, `delivery wasm holds names the sidecar owns: ${found.join(', ')}, against the list ${held.join(', ')}; fix: reach a name through data::shown, or remove one gone from namesHeld`);
}
// What the game's page may hold over the fixture's ceilings; each only falls. The spatial
// index keeps an ordered map of its axes (under the common ceiling on both toolchains), and
// on stable its sorts and float formatting are still linked.
export const SPATIAL_ALLOWANCES = {
  nightly: {},
  stable: { sort: 21_884, float: 20_694 },
};
export function assertKindCeilings(kinds, allow = {}) {
  const orderedLimit = allow.ordered ?? 12_000, ordered = kinds['ordered map']?.bytes ?? 0;
  assert(ordered <= orderedLimit, `ordered map function bodies are ${ordered} bytes; the ceiling is ${orderedLimit}`);
  const sortLimit = allow.sort ?? 9_000, sorts = kinds['slice sort']?.bytes ?? 0;
  assert(sorts <= sortLimit, `slice sort function bodies are ${sorts} bytes; the ceiling is ${sortLimit}`);
  const floatLimit = allow.float ?? 0, floats = kinds['float formatting']?.bytes ?? 0;
  assert(floats <= floatLimit, `float formatting function bodies are ${floats} bytes; the ceiling is ${floatLimit}`);
}
// Until `exact-game-spatial` replaces its two BTreeMaps (`cells` and `axes`), only those
// spatial ordered-map bodies are tolerated in games that link it; any other map is refused.
const SPATIAL_BTREE = /exact_game_spatial::members::Members|[< ]i32, u32[,>]|btree::node::(?:(?:slice_(?:insert|remove)|move_to_slice)::<(?:i32|\[i32; 3\])>|splitpoint)/;
export function assertOrderedSpatialOnly(names) {
  const other = names.filter(n => functionKind(n) === 'ordered map' && !SPATIAL_BTREE.test(n));
  assert.deepEqual(other, [], `non-spatial ordered map bodies linked: ${other.join(', ')}`);
}
export const refusalSources = [
  ['game/data/src/refusal.rs', 3], ['game/web/src/refusal.rs', 59], ['game/2d/src/refusal.rs', 14],
  ['game/render-core/src/refusal.rs', 50], ['game/collide/src/refusal.rs', 17], ['game/kinematic/src/refusal.rs', 8],
  ['game/steer/src/refusal.rs', 18], ['game/camera/src/refusal.rs', 21], ['game/clips/src/refusal.rs', 11],
  ['game/store/src/lending.rs', 1], ['game/core/src/scratch.rs', 1], ['game/input/src/refusal.rs', 2], ['game/fixtures/lantern-field/src/refusal.rs', 2],
];
export function refusalTable(source, expected = 14) {
  const rows = [...source.matchAll(/(\w+)\(([^)]*)\) = "(E\d{4})": "((?:[^"\\\n]|\\.)+)";/g)];
  assert.equal(rows.length, expected, `expected ${expected} refusals, found ${rows.length}`);
  assert.equal(new Set(rows.map(r => r[3])).size, rows.length, 'refusal codes are unique');
  return Object.fromEntries(rows.map(([, , args, code, template]) => [code, {
    template: JSON.parse(`"${template}"`),
    arguments: args.trim() ? args.split(',').map(a => a.trim().split(':')[0].trim()) : [],
  }]));
}
export function assertOneCallDriver(names) { assert.equal(names.filter(name => name.includes('exact_game_web::Session>::call_driver')).length, 1, 'delivery must have one Session call driver'); }
export function functionKind(name) {
  if (name.includes('alloc::collections::btree')) return 'ordered map';
  if (name.includes('core::slice::sort')) return 'slice sort';
  if (name.includes('core::num::imp::flt2dec') || name.includes('core::fmt::float')) return 'float formatting';
  if (name.includes('core::ptr::drop_glue')) return 'drop glue';
  const crate = name.match(/^<?(exact_(?:game|gpu)_\w+?)::/)?.[1];
  if (crate) return crate.replaceAll('_', '-');
  if (/(?:^|::)(?:fmt|panicking|panic|unwrap_failed|expect_failed|assert_failed)(?:::|$)|rust_(?:begin_unwind|panic)|__rg_oom/.test(name)) return 'formatting, strings and panics';
  if (/^(?:<)?(?:alloc|core)::/.test(name)) return 'standard generics';
  return 'other';
}
function normId(from, spec) {
  if (!spec.startsWith('.')) return null;
  const parts = ((from ? from.slice(0, from.lastIndexOf('/') + 1) : './') + spec).split('/'), out = [];
  for (const p of parts) { if (!p || p === '.') continue; if (p === '..') { if (!out.length) return null; out.pop(); } else out.push(p); }
  return './' + out.join('/');
}
/** Bundles canonical virtual modules with pinned rolldown so output is independent of checkout directory. */
export async function bundleJs(entry, sources, { minify = true } = {}) {
  const b = await rolldown({
    input: entry, logLevel: 'silent',
    plugins: [{
      name: 'virtual-game-web',
      resolveId(s, i) { const id = i ? normId(i, s) : s; return id && id in sources ? id : null; },
      load(id) { return id in sources ? sources[id] : null; },
    }],
  });
  try {
    const { output } = await b.generate({ format: 'es', minify, comments: false, entryFileNames: '[name].mjs', chunkFileNames: '[name].mjs' });
    const chunks = output.map(c => ({ file: c.fileName, code: c.code, modules: [...c.moduleIds], isEntry: c.isEntry }));
    return { main: chunks.find(c => c.isEntry), chunks };
  } finally { await b.close(); }
}
/** Removes the ring's standalone test-fixture loader when folding ring.mjs into a game worker bundle. */
export function stripRingFixture(source) {
  const out = source.replace('\n  #module;\n', '\n').replace(/\n  \/\*\*[^*]*\*\/\n  async encode_fixture\([^)]*\) \{[\s\S]*?\n  \}\n/, '\n');
  assert(out !== source && !out.includes('encode_fixture') && !out.includes('fixture.wasm'), 'ring.mjs encode_fixture strip missed; fix: update stripRingFixture');
  return out;
}
/** Refuses a bundled worker that keeps the dead ring fixture path or points at the wrong wasm URL. */
export function assertWorkerWasmUrl(code, check = false) {
  assert(!code.includes('encode_fixture'), 'worker bundle retains dead ring encode_fixture path; fix: strip it when folding ring.mjs');
  const urls = [...code.matchAll(/new URL\(([^,)]*fixture\.wasm[^,)]*),\s*import\.meta\.url\)/g)].map(m => m[1]);
  assert.equal(urls.length, 1, `expected one fixture.wasm URL in worker bundle, found ${urls.length}`);
  assert(check ? urls[0].includes('../fixture.wasm') : /^['"`]\.\/fixture\.wasm['"`]$/.test(urls[0]), `wrong worker fixture.wasm URL: ${urls[0]}`);
}
/** Refuses a delivery module that imports outside its emitted chunk graph or ships unminified code. */
export function assertMinifiedJs(file, code, emitted = [file]) {
  const graph = new Set(emitted);
  for (const m of code.matchAll(/(?:\bfrom\s*|\bimport\s*\(\s*|(?:^|[;}\s])import\s*)(['"`])([^'"`]+)\1/g)) {
    const spec = m[2], target = normId('./' + file, spec)?.slice(2);
    assert(target && graph.has(target), `${file} contains an unbundled or external import (${spec}) outside [${emitted.join(', ')}]; fix: bundle delivery JavaScript through rolldown`);
  }
  const shrunk = minifySync(file, code, { module: true }).code;
  assert(code.length <= shrunk.length + 16, `${file} is not minified (${code.length} bytes vs ${shrunk.length} minified); fix: minify delivery JavaScript through rolldown`);
}
/** Refuses a development build that omitted any unbundled source module. */
export function assertUnbundledDev(files, expected) {
  const missing = expected.filter(f => !files.includes(f));
  assert.deepEqual(missing, [], `development build must stay unbundled; missing: ${missing.join(', ')}`);
}
/** Checks that named exports and message/field uses (outside the protocol table) survive delivery minification. */
export function assertDeliveryPreserved(hostCode, workerCode, messages, hostExports, workerExports) {
  const exportsOf = code => new Set([...[...code.matchAll(/export\s*\{([^}]+)\}/g)].flatMap(m => m[1].split(',').map(s => s.trim().split(/\s+as\s+/).at(-1))), ...[...code.matchAll(/export\s+(?:async\s+)?(?:function|const|let|var|class)\s+(\w+)/g)].map(m => m[1])]);
  for (const [file, code, names] of [['host.mjs', hostCode, hostExports], ['worker.mjs', workerCode, workerExports]]) {
    const got = exportsOf(code), miss = names.filter(n => !got.has(n));
    assert.deepEqual(miss, [], `${file} lost exports after minification: ${miss.join(', ')}`);
  }
  const strip = code => { const out = code.replace(/\{start:\{[^}]+\}(?:,[a-zA-Z_$]\w*:\{[^}]*\})+\}/, '{}'); assert(out !== code, 'protocol table not found in bundle'); return out; };
  const use = (code, k) => new RegExp(`(?<!\\.)\\.${k}\\b|[{,]\\s*${k}\\s*:|(?<!\\$)\\{\\s*${k}\\s*\\}`).test(code);
  const fields = [...new Set(Object.values(messages).flatMap(m => Object.keys(m)))], names = Object.keys(messages);
  for (const [file, body, need] of [['host.mjs', strip(hostCode), names.filter(n => n !== 'reply')], ['worker.mjs', strip(workerCode), names]]) {
    const miss = [...need.filter(m => !new RegExp(`['"\`]${m}['"\`]`).test(body)), ...fields.filter(f => !use(body, f))];
    assert.deepEqual(miss, [], `${file} lost message names or fields after minification: ${miss.join(', ')}`);
  }
}
/** Pre-minification byte shares of each source module included in each shipped bundle. */
export function sourceAttribution(entries, sources) {
  const out = {};
  for (const { file, modules } of entries) {
    const rows = modules.map(id => { const b = Buffer.from(sources[id]); return { file: id.replace(/^\.\//, ''), raw: b.length, gzip: gzipSync(b).length, brotli: brotliCompressSync(b).length }; });
    const rawTotal = rows.reduce((n, r) => n + r.raw, 0);
    out[file] = rows.map(r => ({ ...r, share: Number((r.raw / rawTotal).toFixed(4)) }));
  }
  return out;
}
export async function verifyByteTable(root, table) {
  const files = await Promise.all(table.files.map(async ({ file }) => {
    const body = await readFile(resolve(root, file));
    return { file, raw: body.length, gzip: gzipSync(body).length, brotli: brotliCompressSync(body).length };
  }));
  const total = files.reduce((sum, file) => ({ raw: sum.raw + file.raw, gzip: sum.gzip + file.gzip, brotli: sum.brotli + file.brotli }), { raw: 0, gzip: 0, brotli: 0 });
  assert.deepEqual(files, table.files, 'byte table files differ from disk');
  assert.deepEqual(total, table.total, 'byte table total differs from the files on disk');
}
const run = async (args, env) => {
  assert(['cargo', 'rustc'].includes(args[0]), 'plain exports: no binding generator');
  const child = Bun.spawn(args, { stdout: 'pipe', stderr: 'inherit', env: { ...env, CARGO_BUILD_JOBS: '4' } });
  const text = await new Response(child.stdout).text(); assert.equal(await child.exited, 0, args.join(' ')); return text.trim();
};
/** Serves a build; `seen` is told each path asked for, so a check can count requests a worker makes, and may answer one itself. */
export function serve(port = 8000, root = DEFAULT_DIST, seen = () => {}) {
  return Bun.serve({ port, hostname: '127.0.0.1', async fetch(request) {
    const pathname = decodeURIComponent(new URL(request.url).pathname), answered = await seen(pathname);
    if (answered) return answered;
    const file = resolve(root, '.' + (pathname === '/' ? '/index.html' : pathname));
    if (!file.startsWith(root + '/')) return new Response('Forbidden', { status: 403 });
    const body = Bun.file(file); if (!await body.exists()) return new Response('Not found', { status: 404 });
    return new Response(body, { headers: { 'Content-Type': ({ '.mjs': 'text/javascript', '.wasm': 'application/wasm', '.html': 'text/html' })[extname(file)] ?? 'application/octet-stream' } });
  } });
}
function stripNames(bytes) {
  let at = 8;
  const chunks = [bytes.subarray(0, at)];
  while (at < bytes.length) {
    const begin = at, id = bytes[at++]; let length = 0, shift = 0, byte;
    do { byte = bytes[at++]; length += (byte & 127) * 2 ** shift; shift += 7; } while (byte & 128);
    at += length; assert(at <= bytes.length, 'wasm section length');
    if (id !== 0) chunks.push(bytes.subarray(begin, at));
  }
  return Buffer.concat(chunks);
}
export async function build(argv = process.argv) {
  const game = selectGame(argv), dist = resolve(process.env.GAME_WEB_DIST ?? game.dist);
  const development = argv.includes('--development'), seeded = argv.includes('--seed');
  const seed = seeded ? argv[argv.indexOf('--seed') + 1] : '';
  if (seeded) assertSeed(seed, (await import('./tests/browser.mjs')).seeds);
  const available = execFileSync('df', ['-k', homedir()], { encoding: 'utf8' }).trim().split('\n').at(-1).split(/\s+/)[3];
  assert(Number(available) >= 15 * 1024 * 1024, 'under 15 GiB free; fix: remove this lane’s target directories and stop');
  let rustLines = 0, shippedJsLines = 0, buildJsLines = 0;
  for await (const file of new Bun.Glob('**/*.{rs,mjs}').scan('game/web')) {
    if (/^(dist|target)\/|(^|\/)tests\/|^check.mjs$/.test(file)) continue;
    const lines = (await readFile(`game/web/${file}`, 'utf8')).trimEnd().split('\n').length;
    if (file.endsWith('.rs')) rustLines += lines;
    else if (file === 'build.mjs') buildJsLines += lines;
    else shippedJsLines += lines;
  }
  const jsLines = shippedJsLines + buildJsLines;
  // Rust 946: the 940 base plus six required content-class and header-refusal declarations; shipped JavaScript 402 (never grows) and build script 443.
  assert(rustLines <= 946 && shippedJsLines <= 402 && buildJsLines <= 443, `source ceiling: Rust ${rustLines}/946, shipped JS ${shippedJsLines}/402, build.mjs ${buildJsLines}/443`);
  assertToolchainsAgree(await readFile('loop/tables/units/engine-game-miri.toml', 'utf8'), await readFile('tools/browser/cargo-check.mjs', 'utf8'));
  // Development, tests and native builds stay on the pinned stable compiler.
  const toolchain = development ? { name: 'stable', nightly: false, kind: null } : selectToolchain(argv, process.env);
  const { native, wasm: base } = toolchainEnv(toolchain, process.env);
  const stable = await run(['rustc', '--version'], native);
  assert(!stable.includes('nightly'), `native commands run on ${stable}; fix: pin a stable compiler in rust-toolchain.toml`);
  const probe = Bun.spawnSync(['rustc', '--version'], { env: base, stderr: 'pipe' });
  assert(probe.exitCode === 0, `toolchain ${toolchain.name} is not installed; fix: rustup toolchain install ${toolchain.name} --profile minimal --component rust-src --component llvm-tools`);
  toolchain.version = probe.stdout.toString().trim();
  await mkdir(dist, { recursive: true });
  for (const old of ['ring', 'check', 'schema.mjs', 'protocol.mjs', 'refusal.mjs', 'wire.mjs', 'record.mjs', 'browser-check.mjs']) await rm(`${dist}/${old}`, { recursive: true, force: true });
  const sysroot = await run(['rustc', '--print', 'sysroot'], base);
  if (toolchain.nightly) for (const [path, component] of [['lib/rustlib/src/rust/library/Cargo.lock', 'rust-src'], ...(process.platform === 'darwin' ? [[`lib/rustlib/${process.arch === 'arm64' ? 'aarch64' : 'x86_64'}-apple-darwin/lib/libLLVM.dylib`, 'llvm-tools']] : [])]) {
    assert(await Bun.file(`${sysroot}/${path}`).exists(), `${toolchain.name} lacks ${component}; fix: rustup component add ${component} --toolchain ${toolchain.name}`);
  }
  const remaps = [[homedir(), '/home'], [resolve('.'), '/src'], [sysroot, '/rust/sysroot']];
  const target = toolchain.nightly ? `game/target/web-${toolchain.name}` : 'game/web/target';
  const flags = [...remaps.map(([a, b]) => `--remap-path-prefix=${a}=${b}`), ...(toolchain.nightly ? NIGHTLY_RUSTC : [])];
  const env = { ...base, CARGO_ENCODED_RUSTFLAGS: flags.join('\x1f'), CARGO_TARGET_DIR: resolve(target), CARGO_PROFILE_RELEASE_STRIP: 'debuginfo', CARGO_PROFILE_RELEASE_OPT_LEVEL: 'z' };
  const cfg = { 'one-session': 'web_seed_sessions', 'raise-unwritten': 'exact_render_seed_unwritten', 'cap-unwritten': 'exact_cap_seed_unwritten', 'hook-drops-payload': 'web_seed_drop_payload' }[seed];
  if (cfg) env.CARGO_ENCODED_RUSTFLAGS += `\x1f--cfg=${cfg}`;
  const wasmBuild = extra => run(['cargo', 'build', '--manifest-path', 'game/Cargo.toml', '-p', game.pkg, ...extra, '--target', 'wasm32-unknown-unknown', ...(development ? [] : ['--release']), '--locked', ...(toolchain.nightly ? NIGHTLY_CARGO : [])], env);
  await wasmBuild([]);
  const profile = development ? 'debug' : 'release';
  const namedPath = `${target}/wasm32-unknown-unknown/${profile}/${game.wasm}.wasm`;
  // The optimizer is absent because -Oz increased this wasm's gzip reading from
  // 174,519 to 175,729 bytes even though it reduced the raw file.
  const named = await readFile(namedPath);
  const stripped = stripNames(named), module = await WebAssembly.compile(stripped);
  const seedName = argv.includes('--seed-name') ? argv[argv.indexOf('--seed-name') + 1] : '';
  if (argv.includes('--seed-name')) assert(seedName, '--seed-name requires a sidecar name');
  const wasm = seedName ? Buffer.concat([stripped, Buffer.from(seedName)]) : stripped;
  if (!development) assertNoRefusalSentences(wasm);
  await writeFile(`${dist}/fixture.wasm`, wasm);
  assert.deepEqual(WebAssembly.Module.imports(module), [], 'wasm has no imports');
  const schema = await run(['cargo', 'run', '--manifest-path', 'game/Cargo.toml', '-p', game.pkg, '--example', 'schema', '--quiet'], native);
  // Names live beside the binary: a delivery carries none, and no page fetches them.
  const [shapes, namesLine] = schema.split('\nexport const names = ');
  const sidecar = JSON.parse(namesLine.replace(/;$/, ''));
  await writeFile(`${dist}/names.json`, JSON.stringify(sidecar));
  // Both delivery toolchains are held to their enumerated name lists; each list only falls.
  if (!development) assertNoNames(wasm, sidecar, game.namesHeld(toolchain));
  const messages = JSON.parse(await readFile('game/web/messages.json', 'utf8'));
  const protocol = rows => `// Generated from messages.json.\nexport const messages = ${JSON.stringify(rows)};\n`;
  const tables = await Promise.all(refusalSources.map(async ([path, n]) => refusalTable(await readFile(path, 'utf8'), n)));
  const refusals = Object.assign({}, ...tables);
  assert.equal(Object.keys(refusals).length, tables.reduce((n, t) => n + Object.keys(t).length, 0), 'refusal codes are unique across crates');
  await writeFile(`${dist}/refusals.json`, JSON.stringify(refusals));
  const baseSources = {
    './schema.mjs': shapes + '\n', './protocol.mjs': protocol(messages),
    './host.mjs': await readFile('game/web/host.mjs', 'utf8'), './worker.mjs': await readFile('game/web/worker.mjs', 'utf8'),
    './refusal.mjs': await readFile('game/web/refusal.mjs', 'utf8'), './wire.mjs': await readFile('game/web/wire.mjs', 'utf8'),
    './record.mjs': await readFile('game/web/record.mjs', 'utf8'),
    './ring/ring.mjs': await readFile('gpu/ring/ring.mjs', 'utf8'), './ring/command-reader.mjs': await readFile('gpu/ring/command-reader.mjs', 'utf8'),
    './ring/reply-schema.mjs': await readFile('gpu/ring/reply-schema.mjs', 'utf8'), './ring/shared/replies.mjs': await readFile('gpu/web/shared/replies.mjs', 'utf8'),
  };
  let html = await readFile('game/web/index.html', 'utf8');
  if (game.name === 'lantern-field') {
    const lf = 'game/fixtures/lantern-field/web';
    html = await readFile(`${lf}/index.html`, 'utf8');
    baseSources['./browser-check.mjs'] = await readFile(`${lf}/browser-check.mjs`, 'utf8');
    baseSources['./worker.mjs'] = baseSources['./worker.mjs'].replace(/encode\(\{ bodies:.*?\}, argumentsShape\)/, "encode({ paused: false, moths: options.moths ?? 240, field_scale: options.fieldScale ?? 1, seeded: { name: 'None' } }, argumentsShape)");
    baseSources['./host.mjs'] = baseSources['./host.mjs'].replace(/const keys = \{.*?\};/, "const keys = { ArrowRight: 'right', KeyD: 'right', ArrowLeft: 'left', KeyA: 'left', ArrowUp: 'up', KeyW: 'up', ArrowDown: 'down', KeyS: 'down', Space: 'ring' };");
  }
  if (seed) { const { ringSeed } = await import('./tests/inject.mjs'); baseSources['./ring/ring.mjs'] = ringSeed(baseSources['./ring/ring.mjs'], seed); }
  // The refusal table is fetched at the first refusal, so the first delivery does not count it.
  const files = ['fixture.wasm', 'index.html'];
  let prodSources = baseSources, prodHtml = html, sourceModules;
  if (development) {
    await mkdir(`${dist}/ring/shared`, { recursive: true });
    await writeFile(`${dist}/index.html`, html);
    for (const [id, code] of Object.entries(baseSources)) { const rel = id.slice(2); await writeFile(`${dist}/${rel}`, code); files.push(rel); }
    assertUnbundledDev(files, ['schema.mjs', 'protocol.mjs', 'host.mjs', 'worker.mjs', 'refusal.mjs', 'wire.mjs', 'record.mjs', 'ring/ring.mjs', 'ring/command-reader.mjs', 'ring/reply-schema.mjs', 'ring/shared/replies.mjs']);
  } else {
    const hostExports = ['open'];
    prodSources = { ...baseSources, './ring/ring.mjs': stripRingFixture(baseSources['./ring/ring.mjs']) };
    if (seed === 'drop-barrier-case') prodSources['./worker.mjs'] = prodSources['./worker.mjs'].replace("case 'barrier': return;", '');
    if (seed === 'rename-advance-field') prodSources['./worker.mjs'] = prodSources['./worker.mjs'].replaceAll('data.n', 'data.steps');
    if (game.name === 'lantern-field') {
      prodSources['./host.mjs'] = `${baseSources['./host.mjs']}\nexport { driveTenSeconds } from './browser-check.mjs';\n`;
      prodHtml = html.replace("import { open } from './host.mjs';\nimport { driveTenSeconds } from './browser-check.mjs';", "import { open, driveTenSeconds } from './host.mjs';");
      hostExports.push('driveTenSeconds');
    }
    const minify = !argv.includes('--seed-unminified');
    const hostB = await bundleJs('./host.mjs', prodSources, { minify }), workerB = await bundleJs('./worker.mjs', prodSources, { minify });
    await writeFile(`${dist}/index.html`, prodHtml);
    for (const bundle of [hostB, workerB]) { const emitted = bundle.chunks.map(c => c.file); for (const c of bundle.chunks) { assertMinifiedJs(c.file, c.code, emitted); await writeFile(`${dist}/${c.file}`, c.code); files.push(c.file); } }
    assertWorkerWasmUrl(workerB.main.code, false);
    if (!['drop-barrier-case', 'rename-advance-field'].includes(seed)) assertDeliveryPreserved(hostB.main.code, workerB.main.code, messages, hostExports, ['bindEncoder', 'encodeWire', 'decodeReplies', 'decodeReport', 'encode', 'input', 'argumentsShape', 'seed']);
    sourceModules = sourceAttribution([...hostB.chunks, ...workerB.chunks], prodSources);
  }
  if (argv.includes('--seed-home-path')) await writeFile(`${dist}/fixture.wasm`, Buffer.concat([wasm, Buffer.from(homedir())]));
  for (const name of [...files, 'refusals.json']) assert(!(await readFile(`${dist}/${name}`)).includes(Buffer.from(homedir())), `home path in ${name}; fix: remap compiler paths`);
  const table = await readFile(`${dist}/refusals.json`), onRefusal = { file: 'refusals.json', raw: table.length, gzip: gzipSync(table).length, brotli: brotliCompressSync(table).length };
  const bytes = await Promise.all(files.map(async file => { const b = await readFile(`${dist}/${file}`); return { file, raw: b.length, gzip: gzipSync(b).length, brotli: brotliCompressSync(b).length }; }));
  const total = bytes.reduce((sum, b) => ({ raw: sum.raw + b.raw, gzip: sum.gzip + b.gzip, brotli: sum.brotli + b.brotli }), { raw: 0, gzip: 0, brotli: 0 });
  const accounting = inspectWasm(named);
  const names = execFileSync('c++filt', { input: accounting.functions.map(f => f.name).join('\n') + '\n', encoding: 'utf8' }).trim().split('\n');
  assertOneCallDriver(names);
  const kinds = {};
  accounting.functions.forEach((f, i) => { const k = functionKind(names[i]); kinds[k] ??= { bytes: 0, functions: 0 }; kinds[k].bytes += f.bytes; kinds[k].functions++; });
  if (!development) { if (game.name === 'lantern-field') assertOrderedSpatialOnly(names); assertKindCeilings(kinds, game.allowances(toolchain)); }
  // A seeded build is a mutation the browser check must refuse, not a delivery, and says so.
  const byteTable = { game: game.name, profile, toolchain: { name: toolchain.name, version: toolchain.version }, seed: seed || null, files: bytes, total, onRefusal, ...(sourceModules ? { sourceModules } : {}), ceiling: game.ceiling, within: total.brotli <= game.ceiling, shaders: game.shaders, functionBodies: kinds, codeBytes: accounting.codeBodies, dataBytes: accounting.dataBytes, compressor: `Bun ${Bun.version} gzipSync and brotliCompressSync defaults` };
  await verifyByteTable(dist, byteTable);
  await writeFile(`${dist}/bytes.json`, JSON.stringify(byteTable, null, 2) + '\n');
  if (argv.includes('--check') && game.name === 'drift') {
    await mkdir(`${dist}/check`, { recursive: true });
    await wasmBuild(['--example', 'refusal_probes']);
    const probes = stripNames(await readFile(`${target}/wasm32-unknown-unknown/${profile}/examples/refusal_probes.wasm`));
    if (!development) assertNoRefusalSentences(probes);
    await writeFile(`${dist}/check/probes.wasm`, probes);
    const { instrument } = await import('./tests/inject.mjs');
    const test = instrument(baseSources['./host.mjs'], baseSources['./worker.mjs'], seed, html);
    const checkProtocol = protocol({ ...messages, stats: { id: 'integer' }, lose: { id: 'integer' }, measure: { id: 'integer' }, rate: { id: 'integer' }, wakeTick: { id: 'integer' }, growNext: { id: 'integer' }, armResume: { id: 'integer' }, rawInput: { id: 'integer', bytes: 'bytes' } });
    await writeFile(`${dist}/check/index.html`, test.html); await copyFile(`${dist}/refusals.json`, `${dist}/check/refusals.json`); await copyFile(`${dist}/names.json`, `${dist}/check/names.json`);
    if (development) {
      await writeFile(`${dist}/check/host.mjs`, test.host); await writeFile(`${dist}/check/worker.mjs`, test.worker); await writeFile(`${dist}/check/protocol.mjs`, checkProtocol);
      for (const name of ['schema.mjs', 'refusal.mjs', 'wire.mjs', 'record.mjs']) await writeFile(`${dist}/check/${name}`, baseSources[`./${name}`]);
    } else {
      const checkSources = { ...prodSources, './check/host.mjs': test.host, './check/worker.mjs': test.worker, './check/protocol.mjs': checkProtocol, './check/schema.mjs': baseSources['./schema.mjs'], './check/refusal.mjs': baseSources['./refusal.mjs'], './check/wire.mjs': baseSources['./wire.mjs'], './check/record.mjs': baseSources['./record.mjs'] };
      for (const entry of ['./check/host.mjs', './check/worker.mjs']) { const b = await bundleJs(entry, checkSources), emitted = b.chunks.map(c => c.file); for (const c of b.chunks) { assertMinifiedJs(c.file, c.code, emitted); await writeFile(`${dist}/check/${c.file}`, c.code); } if (entry.endsWith('worker.mjs')) assertWorkerWasmUrl(b.main.code, true); }
    }
  }
  if (argv.includes('--check') && game.name === 'lantern-field') {
    await mkdir(`${dist}/check`, { recursive: true });
    await wasmBuild(['--example', 'capability_refusals']);
    const probes = stripNames(await readFile(`${target}/wasm32-unknown-unknown/${profile}/examples/capability_refusals.wasm`));
    if (!development) assertNoRefusalSentences(probes);
    await writeFile(`${dist}/check/probes.wasm`, probes);
    const worker = baseSources['./worker.mjs'].replaceAll("'./ring/", "'../ring/").replace("'./fixture.wasm'", "options.wasm ? './' + options.wasm : '../fixture.wasm'").replace('// Test worker seam.', "let testTable = '';").replace('const { canvas, facts, options } = data;', "const { canvas, facts, options } = data; testTable = options.table ?? '';").replace("fetch(new URL('./refusals.json', import.meta.url))", "fetch(new URL(testTable || './refusals.json', import.meta.url))");
    const checkHtml = (development ? html : prodHtml).replace('allowFallback:', "wasm: query.get('wasm') ?? '', table: query.get('table') ?? '', allowFallback:");
    await writeFile(`${dist}/check/index.html`, checkHtml); await copyFile(`${dist}/refusals.json`, `${dist}/check/refusals.json`); await copyFile(`${dist}/names.json`, `${dist}/check/names.json`);
    if (development) {
      await writeFile(`${dist}/check/worker.mjs`, worker);
      for (const name of ['host.mjs', 'browser-check.mjs', 'schema.mjs', 'refusal.mjs', 'wire.mjs', 'record.mjs', 'protocol.mjs']) await writeFile(`${dist}/check/${name}`, baseSources[`./${name}`]);
    } else {
      const checkSources = { ...prodSources, './check/host.mjs': prodSources['./host.mjs'].replace("'./browser-check.mjs'", "'../browser-check.mjs'"), './check/worker.mjs': worker, './check/schema.mjs': baseSources['./schema.mjs'], './check/refusal.mjs': baseSources['./refusal.mjs'], './check/wire.mjs': baseSources['./wire.mjs'], './check/record.mjs': baseSources['./record.mjs'], './check/protocol.mjs': baseSources['./protocol.mjs'] };
      for (const entry of ['./check/host.mjs', './check/worker.mjs']) { const b = await bundleJs(entry, checkSources), emitted = b.chunks.map(c => c.file); for (const c of b.chunks) { assertMinifiedJs(c.file, c.code, emitted); await writeFile(`${dist}/check/${c.file}`, c.code); } if (entry.endsWith('worker.mjs')) assertWorkerWasmUrl(b.main.code, true); }
    }
  }
  const recordKind = game.recordKind(toolchain);
  const recorded = recordKind && recordedRow(JSON.parse(await readFile(RECORD, 'utf8')), recordKind, total.brotli);
  if (argv.includes('--check') && recorded && !seed) assertRecorded(total.brotli, recorded, recordKind, game.ceiling);
  const result = { build: 'plain exports', game: game.name, profile, toolchain: `${toolchain.name} (${toolchain.version})`, seed: seed || null, bytes: total, ceiling: game.ceiling, recorded: recorded ? recorded.total + recorded.grow.reduce((n, g) => n + g.bytes, 0) : null, source: { rustLines, jsLines, shippedJsLines, buildJsLines } };
  if (argv.includes('--bytes')) Object.assign(result, byteTable);
  console.log(JSON.stringify(result));
  return { game, dist };
}
if (import.meta.main) {
  const { game, dist } = await build();
  if (process.argv.includes('--serve')) console.log(`${game.title}: http://127.0.0.1:${serve(8000, dist).port}`);
}
