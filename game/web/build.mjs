import assert from 'node:assert/strict';
import { copyFile, mkdir, readFile, writeFile } from 'node:fs/promises';
import { resolve, extname } from 'node:path';
import { homedir } from 'node:os';
import { brotliCompressSync, gzipSync } from 'node:zlib';
import { execFileSync } from 'node:child_process';
import { inspectWasm } from '../../gpu/ring/tests/wasm-bytes.mjs';

const dist = resolve(process.env.GAME_WEB_DIST ?? 'game/web/dist');
export const deliveryRefusalMarkers = [
  ['unsupported save version', "the save's format is version"],
  ['bad argument', 'encode game arguments'],
  ['past tick input', 'stamp it with a tick that has not run'],
  ['draw beyond geometry', 'draw a range inside the geometry registered'],
  ['geometry vertices', 'pass whole vertices of the layout'],
  ['integer atlas refusal', 'pass four bytes a pixel'],
  ['float radius refusal', 'must be positive'],
];
export function assertNoRefusalSentences(wasm, markers = deliveryRefusalMarkers) {
  const found = markers.filter(([, text]) => wasm.includes(Buffer.from(text))).map(([name]) => name);
  assert.deepEqual(found, [], `delivery wasm retains refusal sentences: ${found.join(', ')}`);
}
export function assertKindCeilings(kinds) {
  const ordered = kinds['ordered map']?.bytes ?? 0;
  assert(ordered <= 12_000, `ordered map function bodies are ${ordered} bytes; the ceiling is 12000`);
  const sorts = kinds['slice sort']?.bytes ?? 0;
  assert(sorts <= 9_000, `slice sort function bodies are ${sorts} bytes; the ceiling is 9000`);
  const floats = kinds['float formatting']?.bytes ?? 0;
  assert.equal(floats, 0, `float formatting function bodies are ${floats} bytes; the ceiling is 0`);
}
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
const definedBy = (name, crate) => name.startsWith(`${crate}::`) || name.startsWith(`<${crate}::`);
export function functionKind(name) {
  if (name.includes('alloc::collections::btree')) return 'ordered map';
  if (name.includes('core::slice::sort')) return 'slice sort';
  if (name.includes('core::num::imp::flt2dec') || name.includes('core::fmt::float')) return 'float formatting';
  if (name.includes('core::ptr::drop_glue')) return 'drop glue';
  if (definedBy(name, 'exact_game_core')) return 'exact-game-core';
  if (definedBy(name, 'exact_game_render_core')) return 'exact-game-render-core';
  if (definedBy(name, 'exact_game_store')) return 'exact-game-store';
  if (definedBy(name, 'exact_game_data')) return 'exact-game-data';
  if (/(?:^|::)(?:fmt|panicking|panic|unwrap_failed|expect_failed|assert_failed)(?:::|$)|rust_(?:begin_unwind|panic)|__rg_oom/.test(name)) return 'formatting, strings and panics';
  if (/^(?:<)?(?:alloc|core)::/.test(name)) return 'standard generics';
  return 'other';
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
const run = async (args, env = {}) => {
  assert(['cargo', 'rustc'].includes(args[0]), 'plain exports: no binding generator');
  const child = Bun.spawn(args, { stdout: 'pipe', stderr: 'inherit', env: { ...process.env, CARGO_BUILD_JOBS: '4', ...env } });
  const text = await new Response(child.stdout).text(); assert.equal(await child.exited, 0, args.join(' ')); return text.trim();
};
export function serve(port = 8000, root = dist) {
  return Bun.serve({ port, hostname: '127.0.0.1', async fetch(request) {
    const pathname = decodeURIComponent(new URL(request.url).pathname), file = resolve(root, '.' + (pathname === '/' ? '/index.html' : pathname));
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
async function build() {
  const development = process.argv.includes('--development');
  const available = execFileSync('df', ['-k', homedir()], { encoding: 'utf8' }).trim().split('\n').at(-1).split(/\s+/)[3];
  assert(Number(available) >= 15 * 1024 * 1024, 'under 15 GiB free; fix: remove this lane’s target directories and stop');
  let rustLines = 0, jsLines = 0;
  for await (const file of new Bun.Glob('**/*.{rs,mjs}').scan('game/web')) {
    if (/^(dist|target)\/|(^|\/)tests\/|^check.mjs$/.test(file)) continue;
    const lines = (await readFile(`game/web/${file}`, 'utf8')).trimEnd().split('\n').length;
    if (file.endsWith('.rs')) rustLines += lines; else jsLines += lines;
  }
  assert(rustLines <= 800 && jsLines <= 700, `source ceiling: Rust ${rustLines}/800, JavaScript ${jsLines}/700`);
  await mkdir(`${dist}/ring/shared`, { recursive: true });
  const sysroot = await run(['rustc', '--print', 'sysroot']);
  const remaps = [[homedir(), '/home'], [resolve('.'), '/src'], [sysroot, '/rust/sysroot']];
  const env = { CARGO_ENCODED_RUSTFLAGS: remaps.map(([a, b]) => `--remap-path-prefix=${a}=${b}`).join('\x1f'), CARGO_TARGET_DIR: resolve('game/web/target'), CARGO_PROFILE_RELEASE_STRIP: 'debuginfo', CARGO_PROFILE_RELEASE_OPT_LEVEL: 'z' };
  const seed = process.argv.includes('--seed') ? process.argv[process.argv.indexOf('--seed') + 1] : '';
  if (seed === 'one-session') env.CARGO_ENCODED_RUSTFLAGS += '\x1f--cfg=web_seed_sessions';
  await run(['cargo', 'build', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-web-fixture', '--target', 'wasm32-unknown-unknown', ...(development ? [] : ['--release']), '--locked'], env);
  const profile = development ? 'debug' : 'release';
  const namedPath = `game/web/target/wasm32-unknown-unknown/${profile}/exact_game_web_fixture.wasm`;
  // The optimizer is absent because -Oz increased this wasm's gzip reading from
  // 174,519 to 175,729 bytes even though it reduced the raw file.
  const named = await readFile(namedPath);
  const wasm = stripNames(named), module = await WebAssembly.compile(wasm);
  if (!development) assertNoRefusalSentences(wasm);
  await writeFile(`${dist}/fixture.wasm`, wasm);
  assert.deepEqual(WebAssembly.Module.imports(module), [], 'wasm has no imports');
  const schema = await run(['cargo', 'run', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-web-fixture', '--example', 'schema', '--quiet']);
  await writeFile(`${dist}/schema.mjs`, schema + '\n');
  const messages = JSON.parse(await readFile('game/web/messages.json', 'utf8'));
  const protocol = rows => `// Generated from messages.json.\nexport const messages = ${JSON.stringify(rows)};\n`;
  await writeFile(`${dist}/protocol.mjs`, protocol(messages));
  const tables = [
    refusalTable(await readFile('game/web/src/refusal.rs', 'utf8'), 52),
    refusalTable(await readFile('game/2d/src/refusal.rs', 'utf8'), 14),
    refusalTable(await readFile('game/render-core/src/refusal.rs', 'utf8'), 50),
  ];
  const refusals = Object.assign({}, ...tables);
  assert.equal(Object.keys(refusals).length, tables.reduce((n, t) => n + Object.keys(t).length, 0), 'refusal codes are unique across crates');
  await writeFile(`${dist}/refusals.json`, JSON.stringify(refusals));
  const files = ['fixture.wasm', 'schema.mjs', 'protocol.mjs', 'refusals.json', 'host.mjs', 'worker.mjs', 'refusal.mjs', 'wire.mjs', 'record.mjs', 'index.html'];
  for (const name of ['host.mjs', 'worker.mjs', 'refusal.mjs', 'wire.mjs', 'record.mjs', 'index.html']) await copyFile(`game/web/${name}`, `${dist}/${name}`);
  for (const name of ['ring.mjs', 'command-reader.mjs', 'reply-schema.mjs']) { await copyFile(`gpu/ring/${name}`, `${dist}/ring/${name}`); files.push(`ring/${name}`); }
  if (seed) { const { ringSeed } = await import('./tests/inject.mjs'); await writeFile(`${dist}/ring/ring.mjs`, ringSeed(await readFile(`${dist}/ring/ring.mjs`, 'utf8'), seed)); }
  await copyFile('gpu/web/shared/replies.mjs', `${dist}/ring/shared/replies.mjs`); files.push('ring/shared/replies.mjs');
  if (process.argv.includes('--seed-home-path')) await writeFile(`${dist}/fixture.wasm`, Buffer.concat([wasm, Buffer.from(homedir())]));
  for (const name of files) assert(!(await readFile(`${dist}/${name}`)).includes(Buffer.from(homedir())), `home path in ${name}; fix: remap compiler paths`);
  const bytes = await Promise.all(files.map(async file => { const b = await readFile(`${dist}/${file}`); return { file, raw: b.length, gzip: gzipSync(b).length, brotli: brotliCompressSync(b).length }; }));
  const total = bytes.reduce((sum, b) => ({ raw: sum.raw + b.raw, gzip: sum.gzip + b.gzip, brotli: sum.brotli + b.brotli }), { raw: 0, gzip: 0, brotli: 0 });
  const accounting = inspectWasm(named);
  const names = execFileSync('c++filt', { input: accounting.functions.map(f => f.name).join('\n') + '\n', encoding: 'utf8' }).trim().split('\n');
  assertOneCallDriver(names);
  const kinds = {};
  accounting.functions.forEach((f, i) => {
    const kind = functionKind(names[i]);
    kinds[kind] ??= { bytes: 0, functions: 0 };
    kinds[kind].bytes += f.bytes;
    kinds[kind].functions++;
  });
  if (!development) assertKindCeilings(kinds);
  const byteTable = { profile, files: bytes, total, ceiling: 120 * 1024, within: total.gzip <= 120 * 1024, shaders: 'WGSL strings and palette in fixture.wasm; the atlas is generated at startup', functionBodies: kinds, codeBytes: accounting.codeBodies, dataBytes: accounting.dataBytes, compressor: `Bun ${Bun.version} gzipSync and brotliCompressSync defaults` };
  await verifyByteTable(dist, byteTable);
  await writeFile(`${dist}/bytes.json`, JSON.stringify(byteTable, null, 2) + '\n');
  if (process.argv.includes('--check')) {
    await mkdir(`${dist}/check`, { recursive: true });
    await run(['cargo', 'build', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-web-fixture', '--example', 'refusal_probes', '--target', 'wasm32-unknown-unknown', ...(development ? [] : ['--release']), '--locked'], env);
    const probes = stripNames(await readFile(`game/web/target/wasm32-unknown-unknown/${profile}/examples/refusal_probes.wasm`));
    if (!development) assertNoRefusalSentences(probes);
    await writeFile(`${dist}/check/probes.wasm`, probes);
    const { instrument } = await import('./tests/inject.mjs');
    const test = instrument(await readFile('game/web/host.mjs', 'utf8'), await readFile('game/web/worker.mjs', 'utf8'), seed, await readFile('game/web/index.html', 'utf8'));
    await writeFile(`${dist}/check/host.mjs`, test.host); await writeFile(`${dist}/check/worker.mjs`, test.worker); await writeFile(`${dist}/check/index.html`, test.html);
    for (const name of ['schema.mjs', 'refusals.json', 'refusal.mjs', 'wire.mjs', 'record.mjs']) await copyFile(`${dist}/${name}`, `${dist}/check/${name}`);
    await writeFile(`${dist}/check/protocol.mjs`, protocol({ ...messages, stats: { id: 'integer' }, lose: { id: 'integer' }, measure: { id: 'integer' }, rate: { id: 'integer' }, wakeTick: { id: 'integer' }, growNext: { id: 'integer' }, armResume: { id: 'integer' }, rawInput: { id: 'integer', bytes: 'bytes' } }));
  }
  const result = { build: 'plain exports', profile, bytes: total, ceiling: 120 * 1024, source: { rustLines, jsLines } };
  if (process.argv.includes('--bytes')) Object.assign(result, byteTable);
  console.log(JSON.stringify(result));
}
if (import.meta.main) {
  await build();
  if (process.argv.includes('--serve')) console.log(`Drift: http://127.0.0.1:${serve().port}`);
}
