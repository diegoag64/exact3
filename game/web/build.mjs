import assert from 'node:assert/strict';
import { copyFile, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { basename, extname, join, posix, resolve } from 'node:path';
import { homedir } from 'node:os';
import { brotliCompressSync, gzipSync } from 'node:zlib';
import { execFileSync } from 'node:child_process';
import { rolldown } from 'rolldown';
import { minifySync } from 'rolldown/utils';
import { inspectWasm } from '../../gpu/ring/tests/wasm-bytes.mjs';
import { assertNoPost } from '../post/tests/linked.mjs';
import { stripNames, ledger, compareLedger, assertNoOrderedMap } from './build-ledger.mjs';
import { CEILING, games, selectGame, pageSeams, assertTierLinks } from './pages.mjs';
import { placeStart } from './head.mjs';

/** The web delivery's compiler (LLP 1183 D12): a pinned nightly, std rebuilt for size, panics that abort at once. */
export const NIGHTLY = 'nightly-2026-08-21';
export const NIGHTLY_CARGO = ['-Zbuild-std=std,panic_abort', '-Zbuild-std-features=optimize_for_size'];
export const NIGHTLY_RUSTC = ['-Zunstable-options', '-Cpanic=immediate-abort', '-Zlocation-detail=none'];
import { optimizeWasm, OPTIMIZER_VERSION, resolveOptimizer } from '../scripts/optimizer.mjs';
export { optimizeWasm, OPTIMIZER_VERSION, assertOptimizerVersion } from '../scripts/optimizer.mjs';
import { assertNoDeviceRules } from './tests/devices.mjs';
export { CEILING, TIERS, LINKED, games, selectGame, readPage, pageSeams, assertTierLinks } from './pages.mjs';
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
/** A toolchain kind's row of the record: refused when absent, naming the command that records it, or malformed. */
export function recordedRow(records, kind, command) {
  const row = records[kind];
  assert(row, `${RECORD} has no "${kind}" row; fix: run ${command}, which records this reading as its row`);
  assert(Number.isInteger(row.total) && row.total > 0 && Array.isArray(row.grow), `the ${kind} row of ${RECORD} needs a positive integer total and a grow list`);
  for (const g of row.grow) assert(Number.isInteger(g.bytes) && g.bytes > 0 && typeof g.for === 'string' && g.for.trim(), `a ${kind} grow entry needs a positive integer of bytes and a sentence: ${JSON.stringify(g)}`);
  return row;
}
/**
 * The total under brotli (the same on every Bun; gzip's is the zlib's, printed and never held) only falls, and is under
 * the ceiling once its record is; a grow entry names what added bytes buy. A build may read up to `SLACK` over its record,
 * as one source builds to bytes about a hundred apart from one checkout directory to the next (symbol hashes take the path).
 */
export const SLACK = 512;
export function assertRecorded(bytes, row, kind, ceiling = CEILING, allowance = 0) {
  const limit = row.total + row.grow.reduce((n, g) => n + g.bytes, 0);
  const room = allowance ? `${allowance} are allowed for the page's optional parts, and ${SLACK} for where the tree is checked out` : `${SLACK} are allowed for where the tree is checked out`;
  assert(bytes <= limit + allowance + SLACK, `the ${kind} delivery is ${bytes} bytes under brotli, ${bytes - limit} over its record of ${limit} (${room}); fix: remove the bytes, or add {"bytes": ${bytes - limit}, "for": "what they buy"} to ${kind}.grow in ${RECORD}`);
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
  ['audio batch refusal', 'a batch is missing'],
  ['audio ratio refusal', 'is a finite ratio from 0 up to 256'],
  ['unlisted effect refusal', 'to its Post registration'],
];
export function assertNoRefusalSentences(wasm, markers = deliveryRefusalMarkers) {
  const found = markers.filter(([, text]) => wasm.includes(Buffer.from(text))).map(([name]) => name);
  assert.deepEqual(found, [], `delivery wasm retains refusal sentences: ${found.join(', ')}`);
}
/** What a delivery may not hold of the authoring description (LLP 1183.004 K14), by a function's demangled path: the export's module, and a type's notes for tools; and by its bytes, the marker every record's and variant's notes point at (`exact_game_data::DESCRIBED`), which an optimized build keeps as data where it inlines the function that tells them. A game's listed types and the `Authored` list a resolve walks are allowed. */
export const DESCRIPTIVE = [/(?:^|[<\s])exact_game_core::authoring::describe(?:d::|::|$)/, /(?: as exact_game_data::Data>|^exact_game_data::Data)::about(?:::|$)/];
export const DESCRIBED = Buffer.from('exact-described\x7f', 'latin1');
export function assertNothingDescriptive(names, wasm) {
  const found = [...new Set(names.filter(n => DESCRIPTIVE.some(p => p.test(n))))];
  if (wasm?.includes(DESCRIBED)) found.push('the data of a type\'s notes for tools (its marker)');
  assert.deepEqual(found, [], `a delivery holds the authoring description: ${found.join(', ')}; fix: call \`authoring::describe\` from a native program alone, and walk an \`Authored\` list in a delivery with a \`Listing\` that takes no name or shape`);
}
/** A delivery holds none of the names the sidecar owns but those listed, and each listed one until it goes. */
export function assertNoNames(wasm, names, held) {
  const found = [...new Set(Object.values(names))].filter(name => name.length >= 4 && wasm.includes(Buffer.from(name))).sort();
  assert.deepEqual(found, held, `delivery wasm holds names the sidecar owns: ${found.join(', ')}, against the list ${held.join(', ')}; fix: reach a name through data::shown, or remove one gone from the page's namesHeld`);
}
/** The list a game registers to sound (`exact_game_audio::list()`), as its sidecar names it; and the prefix of the post capability's. */
export const AUDIO_LIST = 'exact-game-audio::exact_game_audio', POST_LISTS = 'exact-game-post::';
/** The page's sound glue is written under `SOUND`, and its picture glue under `ASSETS`, which the build sets: a silent game's bundles drop the one, and a game with no pictures the other. */
export const frameMipCommands = names => names.some(name => /(?:Registrar>?::mip_array|Renderer>?::write_layer_mip)/.test(name));
export const wireMode = (source, reading) => source.replace(/const strict = .+; let offset = 0;/, `const strict = ${reading}, sizing = false, reading = ${reading}; let offset = 0;`).replace('function encode(value, shape, bytes)', reading ? 'function encode(value, shape, bytes)' : 'function encode(value, shape)');
export const soundGate = (source, sounds, assets = false) => source.replace(/\bBRIDGE\b/g, 'false').replace('/* BRIDGE_IMPORTS */', '').replace(/\bSOUND\b/g, String(sounds)).replace(/\bASSETS\b/g, String(assets));
/** A page's HTML begins, as it is parsed, its host module's fetch and its worker, which the first `open` takes when it is
 * the worker it would start (`host.mjs`), and which ends at `pagehide` if none took it; an error before then is kept for
 * `open` to report, and the browser's own report of it prevented. The head goes where `placeStart` (head.mjs) is sure of;
 * where it is not, nothing is inserted, `say` is told why once, and the page starts its worker at `open`. */
export function startEarly(html, say = reason => console.error(`the page's head is not read with confidence (${reason}), so its worker starts at open; fix: end what the head leaves open`), place = placeStart) {
  assert(html.includes('<meta charset="utf-8">'), 'a page\'s HTML has no <meta charset="utf-8">; fix: begin it with one, which the start\'s head follows');
  const { at, unsure } = place(html);
  if (unsure) return (say(unsure), html);
  return `${html.slice(0, at)}<link rel="modulepreload" href="./host.mjs"><script data-worker>{const s=document.currentScript,u=new URL('./worker.mjs',document.baseURI).href,w=s.worker=new Worker(u,{type:'module'});w.url=u;w.onerror=e=>{e.preventDefault();w.failed=e};addEventListener('pagehide',()=>{s.worker?.terminate();delete s.worker})}</script>${html.slice(at)}`;
}
/** The start's timing marks (`MARKS && performance.mark(...)` in `host.mjs` and `worker.mjs`): kept in development and check pages, and defined away in a delivery, which `assertNoCheckOnly` refuses to hold. */
export const marked = code => code.replace(/\bMARKS\b/g, 'true');
/** What only check and architecture builds hold. */
export const CHECK_ONLY = { exports: ['sound_hold', 'sound_rewind', 'sound_confirm', 'exact_scenario_drive_alloc', 'exact_scenario_drive', 'exact_scenario_drive_free_bytes', 'exact_scenario_drive_free_words'], messages: ['rollback'] };
export function assertNoCheckOnly(exports, code) {
  const found = [...CHECK_ONLY.exports.filter(n => exports.includes(n) || code.includes(n)), ...CHECK_ONLY.messages.filter(m => new RegExp(`['"\`]${m}['"\`]|\\b${m}:`).test(code)), ...(/\bperformance\.mark\b|\bMARKS\b/.test(code) ? ['the start\'s timing marks'] : [])];
  assert.deepEqual(found, [], `a delivery holds what a check build alone may: ${found.join(', ')}; fix: export test and architecture hooks only in their check builds`);
}
/** A page's protocol: the messages no capability owns, and those whose `@capability` in messages.json it has. */
export const protocolOf = (table, capabilities = []) => Object.fromEntries(Object.entries(table)
  .filter(([, row]) => !row['@capability'] || capabilities.includes(row['@capability'])).map(([name, { '@capability': _, ...fields }]) => [name, fields]));
/** A game that registers sound exports the sound hook, or it would be silent: refused where its wasm is packaged, naming the line to add. */
export function assertHeard(game, names, exports) {
  const registered = Object.values(names).includes(AUDIO_LIST);
  assert(!registered || exports.includes('sound_new'), `${game} registers sound (exact_game_audio::list()) and its wasm exports no sound hook, so it would play nothing; fix: add exact_game_web_sound::export!(<the game's sounds>); beside exact_game_web::export!`);
  return registered;
}
export function assertKindCeilings(kinds, allow = {}) {
  const orderedLimit = allow.ordered ?? 12_000, ordered = kinds['ordered map']?.bytes ?? 0;
  assert(ordered <= orderedLimit, `ordered map function bodies are ${ordered} bytes; the ceiling is ${orderedLimit}`);
  const sortLimit = allow.sort ?? 9_000, sorts = kinds['slice sort']?.bytes ?? 0;
  assert(sorts <= sortLimit, `slice sort function bodies are ${sorts} bytes; the ceiling is ${sortLimit}`);
  const floatLimit = allow.float ?? 0, floats = kinds['float formatting']?.bytes ?? 0;
  assert(floats <= floatLimit, `float formatting function bodies are ${floats} bytes; the ceiling is ${floatLimit}`);
}
/** The refusal tables a page's refusals.json holds, in its order: the engine's, its own game's (its description's `refusals`) and the audio crate's last. */
export const refusalSources = game => [
  ['game/data/src/refusal.rs', 3], ['game/session/src/refusal.rs', 73], ['game/2d/src/refusal.rs', 35],
  ['game/render-core/src/refusal.rs', 67], ['game/collide/src/refusal.rs', 18], ['game/kinematic/src/refusal.rs', 8],
  ['game/steer/src/refusal.rs', 18], ['game/camera/src/refusal.rs', 21], ['game/clips/src/refusal.rs', 45], ['game/replay/src/refusal.rs', 119],
  ['game/store/src/lending.rs', 1], ['game/core/src/scratch.rs', 1], ['game/core/src/present/scopes.rs', 1], ['game/core/src/content.rs', 10], ['game/scene/src/refusal.rs', 18], ['game/input/src/refusal.rs', 3], ['game/input/src/errors.rs', 8], ['game/mesh/src/refusal.rs', 1],
  ...(game.store ? [['game/durable/src/refusal.rs', 4]] : []),
  ...(game.refusals ? [[join(game.dir, game.refusals.file), game.refusals.count]] : []), ['game/audio/src/refusal.rs', 33],
];
/** Every engine refusal source, including optional capabilities, for the cross-crate collision check. */
export const refusalCheckSources = game => refusalSources({ ...game, store: game.store ?? {} });
export function refusalTable(source, expected = 14) {
  const rows = [...source.matchAll(/(\w+)\(([^)]*)\) = "(E\d{4})": "((?:[^"\\\n]|\\.)+)";/g)];
  assert.equal(rows.length, expected, `expected ${expected} refusals, found ${rows.length}`);
  assert.equal(new Set(rows.map(r => r[3])).size, rows.length, 'refusal codes are unique');
  return Object.fromEntries(rows.map(([, , args, code, template]) => [code, {
    template: JSON.parse(`"${template}"`),
    arguments: args.trim() ? args.split(',').map(a => a.trim().split(':')[0].trim()) : [],
  }]));
}
/** A game nothing reads the deliveries of links no delivery queue: making a reader installs it. */
export function assertNoDeliveryQueue(game, names) {
  const found = names.filter(name => name.includes('exact_game_session::deliver::'));
  assert.deepEqual(found, [], `${game} makes no reader and its wasm links the delivery queue (${found.length} functions); fix: reach the queue only from Session::reader`);
}
/** A game's page JavaScript with every `SOUND` gate deleted whole, the form a silent game's bundles must equal. */
export function withoutSound(source) {
  const out = source.replace(/(?:const|let) \w+ = SOUND\b[^;]*;\s*/g, '').replace(/if \(SOUND\b[^)]*\) [^;]*;\s*/g, '').replace(/\bSOUND && [^;]*;\s?/g, '').replace(/\bSOUND \? \{[^}]*\} : /g, '');
  assert(!/(?<!`)\bSOUND\b(?!`)/.test(out), 'a SOUND gate is in no form withoutSound deletes; fix: write it as `SOUND && call;`, `if (SOUND …) statement;`, `const x = SOUND …;` or `SOUND ? { … } : value`');
  return out;
}
export function assertOneCallDriver(names) { assert.equal(names.filter(name => name.includes('exact_game_session::Session>::call_driver')).length, 1, 'delivery must have one Session call driver'); }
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
/** A relative specifier as the id of the module it names from `from`, or null where it leaves the root. */
function normId(from, spec) {
  const id = spec.startsWith('.') && posix.join(posix.dirname(from ?? './entry'), spec);
  return id && !id.startsWith('..') ? './' + id : null;
}
/** Bundles canonical virtual modules with pinned rolldown so output is independent of checkout directory. */
export async function bundleJs(entry, sources, { minify = true, marks = false } = {}) {
  const b = await rolldown({
    input: entry, logLevel: 'silent', transform: { define: { MARKS: String(marks), BRIDGE: 'false' } },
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
/** A file's bytes raw, under gzip and under brotli; and their sums over files. */
const sizes = body => ({ raw: body.length, gzip: gzipSync(body).length, brotli: brotliCompressSync(body).length });
const summed = rows => rows.reduce((sum, b) => ({ raw: sum.raw + b.raw, gzip: sum.gzip + b.gzip, brotli: sum.brotli + b.brotli }), { raw: 0, gzip: 0, brotli: 0 });
/** Pre-minification byte shares of each source module included in each shipped bundle. */
export function sourceAttribution(entries, sources) {
  return Object.fromEntries(entries.map(({ file, modules }) => {
    const rows = modules.map(id => ({ file: id.replace(/^\.\//, ''), ...sizes(Buffer.from(sources[id])) })), rawTotal = rows.reduce((n, r) => n + r.raw, 0);
    return [file, rows.map(r => ({ ...r, share: Number((r.raw / rawTotal).toFixed(4)) }))];
  }));
}
export async function verifyByteTable(root, table) {
  const files = await Promise.all(table.files.map(async ({ file }) => ({ file, ...sizes(await readFile(resolve(root, file))) })));
  assert.deepEqual(files, table.files, 'byte table files differ from disk');
  assert.deepEqual(summed(files), table.total, 'byte table total differs from the files on disk');
}
/** Each function's demangled name, and the bytes and count of functions of each kind (`functionKind`). */
function functionsOf(counted) {
  const names = execFileSync('c++filt', { input: counted.functions.map(f => f.name).join('\n') + '\n', encoding: 'utf8' }).trim().split('\n'), kinds = {};
  counted.functions.forEach((f, i) => { const k = functionKind(names[i]); kinds[k] ??= { bytes: 0, functions: 0 }; kinds[k].bytes += f.bytes; kinds[k].functions++; });
  return { names, kinds };
}
/** A store entry is reached only by a game that exports it. */
export function assertStoreLinks(game, exports, names) {
  assert.equal(exports.includes('resume_live'), !!game.store, `resume_live export ${game.store ? 'missing from a store page' : 'linked by a page with no store'}`);
  if (!game.store) assert(!names.some(name => /^<?exact_game_web_store::/.test(name)), 'a page with no store links its module; fix: invoke its export only for a store page');
}
/** Origin refusals read compiler names; optimized names attribute only surviving bodies. */
export function assertCompilerLinks(bytes, { game, kind, sidecar = {}, heard = false, mixer = false }) {
  const accounting = inspectWasm(bytes), { names, kinds } = functionsOf(accounting), links = ledger(bytes, accounting, names);
  assertNoOrderedMap(links.functions);
  assertKindCeilings(kinds, mixer ? {} : game.allowances?.[kind]);
  assertNothingDescriptive(names, bytes);
  assertNoDeviceRules(game.name, names);
  if (mixer) return;
  assertOneCallDriver(names);
  if (!Object.values(sidecar).some(name => name.startsWith(POST_LISTS))) assertNoPost(names, bytes);
  if (!heard && !WebAssembly.Module.exports(new WebAssembly.Module(bytes)).some(e => e.name === 'messages_attach')) assertNoDeliveryQueue(game.name, names);
  assertTierLinks(game, links.rows);
}
const run = async (args, env) => {
  assert(['cargo', 'rustc'].includes(args[0]), 'plain exports: no binding generator');
  const child = Bun.spawn(args, { stdout: 'pipe', stderr: 'inherit', env: { ...env, CARGO_BUILD_JOBS: '4' } });
  const text = await new Response(child.stdout).text(); assert.equal(await child.exited, 0, args.join(' ')); return text.trim();
};
/** Serves a build; `seen` is told each path asked for, so a check can count requests a worker makes, and may answer one itself. */
export function serve(port, root, seen = () => {}) {
  return Bun.serve({ port, hostname: '127.0.0.1', async fetch(request) {
    const pathname = decodeURIComponent(new URL(request.url).pathname), answered = await seen(pathname);
    if (answered) return answered;
    const file = resolve(root, '.' + (pathname === '/' ? '/index.html' : pathname));
    if (!file.startsWith(root + '/')) return new Response('Forbidden', { status: 403 });
    const body = Bun.file(file); if (!await body.exists()) return new Response('Not found', { status: 404 });
    return new Response(body, { headers: { 'Content-Type': ({ '.mjs': 'text/javascript', '.wasm': 'application/wasm', '.html': 'text/html' })[extname(file)] ?? 'application/octet-stream' } });
  } });
}
export async function build(argv = process.argv) {
  let game = await selectGame(argv);
  const dist = resolve(process.env.GAME_WEB_DIST ?? game.dist);
  const development = argv.includes('--development'), seeded = argv.includes('--seed');
  const seed = seeded ? argv[argv.indexOf('--seed') + 1] : '';
  if (seeded) {
    const { pageSeeds, pageSeed } = await import('./tests/inject.mjs');
    assertSeed(seed, [...(await import('./tests/browser.mjs')).seeds, ...pageSeeds, ...(game.check?.seeds ?? [])]);
    game = pageSeed(game, seed);
  }
  const available = execFileSync('df', ['-k', homedir()], { encoding: 'utf8' }).trim().split('\n').at(-1).split(/\s+/)[3];
  assert(Number(available) >= 15 * 1024 * 1024, 'under 15 GiB free; fix: remove this lane’s target directories and stop');
  let rustLines = 0, shippedJsLines = 0, buildJsLines = 0;
  for await (const file of new Bun.Glob('**/*.{rs,mjs}').scan('game/web')) {
    if (/^(dist|target)\/|(^|\/)tests\/|^check.mjs$|(^|\/)page\.mjs$/.test(file)) continue;
    const lines = (await readFile(`game/web/${file}`, 'utf8')).trimEnd().split('\n').length;
    if (file.endsWith('.rs')) rustLines += lines;
    else if (file === 'build-ledger.mjs') assert(lines <= 90, 'ledger source ceiling: 90 lines');
    else if (file === 'pages.mjs') assert(lines <= 101, `page description reader ceiling: ${lines}/101 lines`);
    else if (file === 'head.mjs') assert(lines <= 100, `the head's reader ceiling: ${lines}/${100} lines`);
    else if (file === 'build.mjs') buildJsLines += lines;
    else shippedJsLines += lines;
  }
  const jsLines = shippedJsLines + buildJsLines;
  // Capability and build ceilings count their source even when a page omits them.
  // The optional host bridge adds Rust 120, 86 script lines (typed input, callbacks, withdrawals, acknowledged packets, bounded sends, holds reconciled) and this file 11.
  const ceilings = [946 + 685 + 120 + 120, 402 + 175 + 45 + 236 + 21 + 35 + 3 + 86, 511 + 9 + 5 + 4 + 5 + 6];
  assert(rustLines <= ceilings[0] && shippedJsLines <= ceilings[1] && buildJsLines <= ceilings[2], `source ceiling: Rust ${rustLines}/${ceilings[0]}, shipped JS ${shippedJsLines}/${ceilings[1]}, build.mjs ${buildJsLines}/${ceilings[2]}`);
  assertToolchainsAgree(await readFile('loop/tables/units/engine-game-miri.toml', 'utf8'), await readFile('tools/browser/cargo-check.mjs', 'utf8'));
  // Development, tests and native builds stay on the pinned stable compiler.
  const markers = [...deliveryRefusalMarkers, ...(game.refusals?.marker ? [[`${game.name} refusal`, game.refusals.marker]] : [])];
  const toolchain = development ? { name: 'stable', nightly: false, kind: null } : selectToolchain(argv, process.env);
  if (!development) await resolveOptimizer(); // Before anything is compiled: a delivery with no pinned optimizer is refused here.
  const { native, wasm: base } = toolchainEnv(toolchain, process.env);
  const stable = await run(['rustc', '--version'], native);
  assert(!stable.includes('nightly'), `native commands run on ${stable}; fix: pin a stable compiler in rust-toolchain.toml`);
  const probe = Bun.spawnSync(['rustc', '--version'], { env: base, stderr: 'pipe' });
  assert(probe.exitCode === 0, `toolchain ${toolchain.name} is not installed; fix: rustup toolchain install ${toolchain.name} --profile minimal --component rust-src --component llvm-tools`);
  toolchain.version = probe.stdout.toString().trim();
  await mkdir(dist, { recursive: true });
  for (const old of ['ring', 'check', 'schema.mjs', 'protocol.mjs', 'refusal.mjs', 'wire.mjs', 'worker-wire.mjs', 'bridge-read.mjs', 'record.mjs', 'store.mjs', 'browser-check.mjs']) await rm(`${dist}/${old}`, { recursive: true, force: true });
  const sysroot = await run(['rustc', '--print', 'sysroot'], base);
  if (toolchain.nightly) for (const [path, component] of [['lib/rustlib/src/rust/library/Cargo.lock', 'rust-src'], ...(process.platform === 'darwin' ? [[`lib/rustlib/${process.arch === 'arm64' ? 'aarch64' : 'x86_64'}-apple-darwin/lib/libLLVM.dylib`, 'llvm-tools']] : [])]) {
    assert(await Bun.file(`${sysroot}/${path}`).exists(), `${toolchain.name} lacks ${component}; fix: rustup component add ${component} --toolchain ${toolchain.name}`);
  }
  const remaps = [[homedir(), '/home'], [resolve('.'), '/src'], [sysroot, '/rust/sysroot']];
  const target = toolchain.nightly ? `game/target/web-${toolchain.name}` : 'game/web/target';
  const flags = [...remaps.map(([a, b]) => `--remap-path-prefix=${a}=${b}`), ...(toolchain.nightly ? NIGHTLY_RUSTC : [])];
  const env = { ...base, CARGO_ENCODED_RUSTFLAGS: flags.join('\x1f'), CARGO_TARGET_DIR: resolve(target), CARGO_PROFILE_RELEASE_STRIP: 'debuginfo', CARGO_PROFILE_RELEASE_OPT_LEVEL: 'z' };
  const { soundCfg } = await import('./tests/heard.mjs');
  const cfg = { 'one-session': 'web_seed_sessions', 'raise-unwritten': 'exact_render_seed_unwritten', 'cap-unwritten': 'exact_cap_seed_unwritten', 'hook-drops-payload': 'web_seed_drop_payload', 'delivery-linked': 'web_seed_linked', 'post-picture': 'exact_post_seed', 'digest-unchecked': 'web_seed_digest_unchecked', 'rebuild-gate-open': 'web_seed_rebuild_gate_open' }[seed] ?? (soundCfg[seed] && `exact_sound_seed="${soundCfg[seed]}"`);
  if (cfg) env.CARGO_ENCODED_RUSTFLAGS += `\x1f--cfg=${cfg}`;
  const schemaEnv = cfg ? { ...native, CARGO_ENCODED_RUSTFLAGS: `--cfg=${cfg}`, CARGO_TARGET_DIR: resolve('game/target/web-seeded-native') } : native;
  const speed = (process.env.EXACT_GAME_WEB_SPEED ?? '').split(',').filter(Boolean).map(p => p.split(':'));
  assert(speed.every(([p, level = '3']) => ['render-core', 'store', 'core'].includes(p) && ['1', '2', '3', 's', 'z'].includes(level)), 'unknown speed package or level');
  const optimizations = development ? [] : speed.flatMap(([p, level = '3']) => ['--config', `profile.release.package.exact-game-${p}.opt-level=${isNaN(Number(level)) ? JSON.stringify(level) : level}`]);
  const wasmBuild = (extra, pkg = game.package) => run(['cargo', 'build', '--manifest-path', 'game/Cargo.toml', '-p', pkg, ...extra, ...optimizations, '--target', 'wasm32-unknown-unknown', ...(development ? [] : ['--release']), '--locked', ...(toolchain.nightly ? NIGHTLY_CARGO : [])], env);
  await wasmBuild(game.entry ? ['--example', game.entry] : []);
  const profile = development ? 'debug' : 'release';
  const sourcePath = `${target}/wasm32-unknown-unknown/${profile}/${game.entry ? `examples/${game.entry}` : game.wasm}.wasm`;
  const compiler = await readFile(sourcePath), compilerModule = await WebAssembly.compile(compiler);
  const schema = await run(['cargo', 'run', '--manifest-path', 'game/Cargo.toml', '-p', game.package, '--example', 'schema', '--quiet'], schemaEnv);
  const [shapes, namesLine] = schema.split('\nexport const names = ');
  const sidecar = JSON.parse(namesLine.replace(/;$/, ''));
  await writeFile(`${dist}/names.json`, JSON.stringify(sidecar));
  const exports = WebAssembly.Module.exports(compilerModule).map(e => e.name);
  assertStoreLinks(game, exports, functionsOf(inspectWasm(compiler)).names);
  const heard = assertHeard(game.name, sidecar, exports), bridge = exports.includes('bridge_new');
  if (development) {
    const { names } = functionsOf(inspectWasm(compiler));
    assertOneCallDriver(names);
    if (!heard && !exports.includes('messages_attach')) assertNoDeliveryQueue(game.name, names);
  }
  const named = await optimizeWasm(sourcePath, development, { check: bytes => assertCompilerLinks(bytes, { game, kind: toolchain.kind, sidecar, heard }) });
  const stripped = stripNames(named), module = await WebAssembly.compile(stripped);
  const seedName = argv.includes('--seed-name') ? argv[argv.indexOf('--seed-name') + 1] : '';
  if (argv.includes('--seed-name')) assert(seedName, '--seed-name requires a sidecar name');
  const wasm = seedName ? Buffer.concat([stripped, Buffer.from(seedName)]) : stripped;
  if (!development) assertNoRefusalSentences(wasm, markers);
  await writeFile(`${dist}/fixture.wasm`, wasm);
  assert.deepEqual(WebAssembly.Module.imports(module), [], 'wasm has no imports');
  // A game with pictures from files (its description's `assets`): the bake, one command, writes its records, catalogue and facts into the page's assets/.
  if (game.assets) {
    const description = resolve(target, `${game.wasm}.description`), from = join(game.dir, game.assets);
    await run(['cargo', 'run', '--manifest-path', 'game/Cargo.toml', '-p', game.package, '--example', 'description', '--quiet', '--', description], native);
    await run(['cargo', 'run', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-scene-text', '--bin', 'scene-check', '--quiet', '--', description, from, '--assets', from, `${dist}/assets`], native);
  }

  if (!development) assertNoNames(wasm, sidecar, game.namesHeld?.[toolchain.kind] ?? []);
  const messages = protocolOf(JSON.parse(await readFile('game/web/messages.json', 'utf8')), [...(heard ? ['sound'] : []), ...(bridge ? ['bridge'] : [])]);
  const protocol = rows => `// Generated from messages.json.\nexport const messages = ${JSON.stringify(rows)};\n`;
  const tables = await Promise.all(refusalSources(game).map(async ([path, n]) => refusalTable(await readFile(path, 'utf8'), n)));
  const refusals = Object.assign({}, ...tables);
  assert.equal(Object.keys(refusals).length, tables.reduce((n, t) => n + Object.keys(t).length, 0), 'refusal codes are unique across crates');
  // A game that sounds names a sound or a bus in a refusal by its id; the page names it from these.
  if (heard) refusals.names = JSON.parse(await run(['cargo', 'run', '--manifest-path', 'game/Cargo.toml', '-p', game.package, '--example', 'sounds', '--quiet'], schemaEnv));
  await writeFile(`${dist}/refusals.json`, JSON.stringify(refusals));
  const baseSources = {
    './schema.mjs': shapes + '\n', './protocol.mjs': protocol(messages),
    './host.mjs': await readFile('game/web/host.mjs', 'utf8'), './worker.mjs': await readFile('game/web/worker.mjs', 'utf8'),
    './refusal.mjs': await readFile('game/web/refusal.mjs', 'utf8'), './wire.mjs': await readFile('game/web/wire.mjs', 'utf8'),
    './record.mjs': await readFile('game/web/record.mjs', 'utf8'),
    './ring/ring.mjs': await readFile('gpu/ring/ring.mjs', 'utf8'), './ring/command-reader.mjs': await readFile('gpu/ring/command-reader.mjs', 'utf8'),
    './ring/reply-schema.mjs': await readFile('gpu/ring/reply-schema.mjs', 'utf8'), './ring/shared/replies.mjs': await readFile('gpu/web/shared/replies.mjs', 'utf8'),
  };
  if (game.store) baseSources['./store.mjs'] = await readFile('game/web/store.mjs', 'utf8');
  // A game that sounds fetches these beside its page; a silent one bundles none (the seed `sound-eager` gives it them).
  // These entry points are kept out of line so the compiler's links name frames that can carry mips.
  const mips = development || frameMipCommands(functionsOf(inspectWasm(compiler)).names);
  baseSources['./ring/command-reader.mjs'] = baseSources['./ring/command-reader.mjs'].replaceAll('EXACT_GPU_MIPS', String(mips));
  const { soundSeed } = await import('./tests/inject.mjs'), soundFiles = ['sound.mjs', 'sound-worker.mjs', 'worklet.mjs'], gated = heard || seed === 'sound-eager';
  if (gated) for (const name of soundFiles) baseSources[`./${name}`] = soundSeed(name, await readFile(`game/web/${name}`, 'utf8'), seed);
  const html = startEarly(await readFile(game.html ? join(game.dir, game.html) : 'game/web/index.html', 'utf8'));
  // A check module the page imports beside `open` (its description's `check.module`) is bundled into the delivery's host.
  const checkModule = game.check?.module && `./${basename(game.check.module)}`;
  if (checkModule) baseSources[checkModule] = await readFile(join(game.dir, game.check.module), 'utf8');
  pageSeams(baseSources, game);
  baseSources['./host.mjs'] = baseSources['./host.mjs'].replace('/* BRIDGE_IMPORTS */', bridge ? "import { encode, decode, encodedSize } from './wire.mjs'; import { publications, messagesIn, messagesOut, bridgeWire, actions } from './schema.mjs';" : '');
  if (bridge) {
    baseSources['./worker-wire.mjs'] = wireMode(baseSources['./wire.mjs'], false);
    baseSources['./bridge-read.mjs'] = wireMode(baseSources['./wire.mjs'], true);
    baseSources['./worker.mjs'] = baseSources['./worker.mjs'].replace("from './wire.mjs'", "from './worker-wire.mjs'");
  }
  baseSources['./worker.mjs'] = baseSources['./worker.mjs'].replace('/* BRIDGE_IMPORTS */', bridge ? "import { decode } from './bridge-read.mjs'; import { messagesIn } from './schema.mjs';" : '');
  for (const id of ['./host.mjs', './worker.mjs', './wire.mjs']) baseSources[id] = baseSources[id].replace(/\bBRIDGE\b/g, String(bridge)).replace('function encode(value, shape, bytes)', bridge ? 'function encode(value, shape, bytes)' : 'function encode(value, shape)');
  // A game with pictures from files fetches its asset glue beside its page; another bundles none of it.
  if (game.assets) baseSources['./assets.mjs'] = await readFile('game/web/assets.mjs', 'utf8');
  for (const name of ['./host.mjs', './worker.mjs']) baseSources[name] = baseSources[name].replace(/\bASSETS\b/g, String(!!game.assets));
  const bare = {};
  for (const name of ['./host.mjs', './worker.mjs']) { const without = withoutSound(baseSources[name]); bare[name] = [baseSources[name] = soundGate(baseSources[name], gated), without]; }
  if (seed) { const { ringSeed } = await import('./tests/inject.mjs'); baseSources['./ring/ring.mjs'] = ringSeed(baseSources['./ring/ring.mjs'], seed); }
  // The refusal table is fetched at the first refusal, so the first delivery does not count it.
  const files = ['fixture.wasm', 'index.html'];
  let prodSources = baseSources, prodHtml = html, sourceModules;
  if (development) {
    if (seed.startsWith('publish-')) (await import('./tests/inject.mjs')).deliverySeed(baseSources, seed);
    await mkdir(`${dist}/ring/shared`, { recursive: true });
    await writeFile(`${dist}/index.html`, html);
    for (const [id, code] of Object.entries(baseSources)) { const rel = id.slice(2); await writeFile(`${dist}/${rel}`, marked(code)); files.push(rel); }
    assertUnbundledDev(files, ['schema.mjs', 'protocol.mjs', 'host.mjs', 'worker.mjs', 'refusal.mjs', 'wire.mjs', 'record.mjs', 'ring/ring.mjs', 'ring/command-reader.mjs', 'ring/reply-schema.mjs', 'ring/shared/replies.mjs', ...(bridge ? ['worker-wire.mjs', 'bridge-read.mjs'] : []), ...(game.store ? ['store.mjs'] : []), ...(heard ? soundFiles : []), ...(game.assets ? ['assets.mjs'] : [])]);
  } else {
    const hostExports = ['open'];
    prodSources = { ...baseSources, './ring/ring.mjs': stripRingFixture(baseSources['./ring/ring.mjs']) };
    const unpreserved = seed && (await import('./tests/inject.mjs')).deliverySeed(prodSources, seed);
    if (checkModule) {
      const names = game.check.exports.join(', ');
      prodSources['./host.mjs'] = `${baseSources['./host.mjs']}\nexport { ${names} } from '${checkModule}';\n`;
      prodHtml = html.replace(`import { open } from './host.mjs';\nimport { ${names} } from '${checkModule}';`, `import { open, ${names} } from './host.mjs';`);
      assert(prodHtml !== html, `${game.html} does not import { ${names} } from '${checkModule}' on the line after open's; fix: import them so, and the delivery imports both from its host`);
      hostExports.push(...game.check.exports);
    }
    const minify = !argv.includes('--seed-unminified');
    const hostB = await bundleJs('./host.mjs', prodSources, { minify }), workerB = await bundleJs('./worker.mjs', prodSources, { minify });
    // The worklet runs on the audio thread, in a scope of its own: a bundle of its own.
    const workletB = heard && await bundleJs('./worklet.mjs', prodSources, { minify });
    await writeFile(`${dist}/index.html`, prodHtml);
    for (const bundle of [hostB, workerB, ...(heard ? [workletB] : [])]) { const emitted = bundle.chunks.map(c => c.file); for (const c of bundle.chunks) { assertMinifiedJs(c.file, c.code, emitted); if (files.includes(c.file)) assert.equal(await readFile(`${dist}/${c.file}`, 'utf8'), c.code, `${c.file} differs between entry bundles`); else { await writeFile(`${dist}/${c.file}`, c.code); files.push(c.file); } } }
    assertWorkerWasmUrl(workerB.main.code, false);
    if (!unpreserved) assertDeliveryPreserved(hostB.chunks.map(c => c.code).join('\n'), workerB.chunks.map(c => c.code).join('\n'), messages, hostExports, ['bindEncoder', 'encodeWire', 'decodeReplies', 'decodeReport', 'encode', 'input', 'argumentsShape', 'seed']);
    // A silent game's bundles are those of its sources with the sound glue deleted and the sound files absent.
    if (!heard && !unpreserved) for (const [entry, shipped] of [['./host.mjs', hostB], ['./worker.mjs', workerB]]) {
      const sources = { ...prodSources }; for (const [name, [gatedText, bareText]] of Object.entries(bare)) { assert(sources[name].includes(gatedText)); sources[name] = sources[name].replace(gatedText, () => bareText); }
      for (const name of soundFiles) delete sources[`./${name}`];
      const without = await bundleJs(entry, sources, { minify }), files = b => b.chunks.map(c => [c.file, c.code]);
      assert(JSON.stringify(files(shipped)) === JSON.stringify(files(without)), `${game.name}'s ${entry.slice(2)} is not what it bundles to with its sound glue deleted and the sound files absent; fix: gate the glue under SOUND in a form withoutSound deletes`);
    }
    sourceModules = sourceAttribution([...hostB.chunks, ...workerB.chunks, ...(heard ? workletB.chunks : [])], prodSources);
    if (!game.store) assert(!Object.values(sourceModules).flat().some(row => row.file === 'store.mjs'), 'a page without store includes its module; fix: keep the store source out of its bundle graph');
    assertNoCheckOnly(WebAssembly.Module.exports(module).map(e => e.name), [hostB, workerB, ...(heard ? [workletB] : [])].flatMap(b => b.chunks.map(c => c.code)).join('\n'));
  }
  // The mixer module: its own wasm, built by the same compiler with the same flags.
  let mixer;
  if (heard) {
    await wasmBuild([], 'exact-game-audio-web');
    const mixerNamed = await optimizeWasm(`${target}/wasm32-unknown-unknown/${profile}/exact_game_audio_web.wasm`, development, { check: bytes => assertCompilerLinks(bytes, { game, kind: toolchain.kind, mixer: true }) }), mixerWasm = stripNames(mixerNamed);
    assert.deepEqual(WebAssembly.Module.imports(await WebAssembly.compile(mixerWasm)), [], 'mixer.wasm has no imports');
    if (!development) assertNoRefusalSentences(mixerWasm);
    await writeFile(`${dist}/mixer.wasm`, mixerWasm); files.push('mixer.wasm');
    const counted = inspectWasm(mixerNamed), { names: demangled, kinds: mixerKinds } = functionsOf(counted);
    if (!development) assertKindCeilings(mixerKinds);
    mixer = { functionBodies: mixerKinds, functions: counted.functions.map((f, i) => ({ name: demangled[i], bytes: f.bytes })).sort((a, b) => b.bytes - a.bytes).slice(0, 20) };
  }
  if (argv.includes('--seed-home-path')) await writeFile(`${dist}/fixture.wasm`, Buffer.concat([wasm, Buffer.from(homedir())]));
  for (const name of [...files, 'refusals.json']) assert(!(await readFile(`${dist}/${name}`)).includes(Buffer.from(homedir())), `home path in ${name}; fix: remap compiler paths`);
  const onRefusal = { file: 'refusals.json', ...sizes(await readFile(`${dist}/refusals.json`)) };
  const bytes = await Promise.all(files.map(async file => ({ file, ...sizes(await readFile(`${dist}/${file}`)) }))), total = summed(bytes);
  const accounting = inspectWasm(named), { names, kinds } = functionsOf(accounting);
  if (!development) assertKindCeilings(kinds, game.allowances?.[toolchain.kind]);
  const recordKind = toolchain.kind && (game.record?.[toolchain.kind] ?? `${game.name}-${toolchain.kind}`), wasmLedger = ledger(named, accounting, names);
  const recordCommand = `bun game/web/build.mjs --game ${game.name}${argv.includes('--store') ? ' --check --store' : ''}${toolchain.name === NIGHTLY ? '' : ` --toolchain ${toolchain.name}`} --record`, recording = argv.includes('--record') && recordKind && !seed;
  const ledgers = JSON.parse(await readFile('game/web/bytes-ledger-recorded.json', 'utf8'));
  if (recording) { const { functions: _f, ...reference } = wasmLedger; ledgers[recordKind] = reference; await writeFile('game/web/bytes-ledger-recorded.json', JSON.stringify(ledgers, null, 2) + '\n'); }
  const ledgerDelta = compareLedger(wasmLedger, ledgers[recordKind], recordKind, recordCommand);
  await writeFile(`${dist}/ledger.json`, JSON.stringify({ ...wasmLedger, delta: ledgerDelta }, null, 2) + '\n');
  // A seeded build is a mutation the browser check must refuse, not a delivery, and says so.
  const byteTable = { game: game.name, profile, toolchain: { name: toolchain.name, version: toolchain.version }, optimizer: development ? null : OPTIMIZER_VERSION, seed: seed || null, files: bytes, total, onRefusal, ...(sourceModules ? { sourceModules } : {}), ...(mixer ? { mixer } : {}), ceiling: game.ceiling, within: total.brotli <= game.ceiling, shaders: game.shaders, ledger: { file: 'ledger.json', total: wasmLedger.total, rows: wasmLedger.rows, delta: ledgerDelta }, functionBodies: kinds, codeBytes: accounting.codeBodies, dataBytes: accounting.dataBytes, compressor: `Bun ${Bun.version} gzipSync and brotliCompressSync defaults` };
  await verifyByteTable(dist, byteTable);
  await writeFile(`${dist}/bytes.json`, JSON.stringify(byteTable, null, 2) + '\n');
  if (argv.includes('--check') && game.check?.example) {
    // Its check page: an instrumented copy of the page, which counts and seeds the page's own
    // work; or the page itself, which loads the probes (`?wasm=`) and a refusal table (`?table=`).
    const { example, wasm: probe, instrument: instrumented } = game.check, { instrument, probing, soundCheck } = await import('./tests/inject.mjs');
    await mkdir(`${dist}/check`, { recursive: true });
    await wasmBuild(['--example', example]);
    const probes = stripNames(await optimizeWasm(`${target}/wasm32-unknown-unknown/${profile}/examples/${example}.wasm`, development));
    if (!development) assertNoRefusalSentences(probes, markers);
    await writeFile(`${dist}/check/${probe}`, probes);
    const test = instrumented ? instrument(baseSources['./host.mjs'], baseSources['./worker.mjs'], seed, html) : probing(prodSources['./host.mjs'], baseSources['./worker.mjs'], prodHtml, checkModule);
    const checkProtocol = protocol({ ...messages, ...test.messages });
    const shared = ['schema.mjs', 'refusal.mjs', 'wire.mjs', 'record.mjs', ...(bridge ? ['worker-wire.mjs', 'bridge-read.mjs'] : []), ...(game.store ? ['store.mjs'] : []), ...(checkModule ? [checkModule.slice(2)] : [])];
    // The check's sound chunks are emitted beside the check page and fetch the page's worklet and mixer.
    const checkSources = { ...prodSources, './check/host.mjs': test.host, './check/worker.mjs': test.worker, './check/protocol.mjs': checkProtocol, ...Object.fromEntries([...shared.map(name => [name, baseSources[`./${name}`]]), ...Object.entries(gated ? soundCheck(prodSources) : {})].map(([name, code]) => [`./check/${name}`, code])) };
    await writeFile(`${dist}/check/index.html`, test.html); await copyFile(`${dist}/refusals.json`, `${dist}/check/refusals.json`); await copyFile(`${dist}/names.json`, `${dist}/check/names.json`);
    if (development) for (const [id, code] of Object.entries(checkSources).filter(([id]) => id.startsWith('./check/'))) await writeFile(`${dist}/${id.slice(2)}`, marked(code));
    else for (const entry of ['./check/host.mjs', './check/worker.mjs']) { const b = await bundleJs(entry, checkSources, { marks: true }), emitted = b.chunks.map(c => c.file); for (const c of b.chunks) { assertMinifiedJs(c.file, c.code, emitted); await writeFile(`${dist}/check/${c.file}`, c.code); } if (entry.endsWith('worker.mjs')) assertWorkerWasmUrl(b.main.code, true); }
  }
  const records = JSON.parse(await readFile(RECORD, 'utf8'));
  if (recording && !records[recordKind]) await writeFile(RECORD, JSON.stringify({ ...records, [recordKind]: { total: total.brotli, grow: [] } }, null, 2) + '\n');
  const recorded = recordKind && recordedRow(JSON.parse(await readFile(RECORD, 'utf8')), recordKind, recordCommand);
  if (argv.includes('--check') && recorded && !seed) assertRecorded(total.brotli, recorded, recordKind, game.ceiling);
  const result = { build: 'plain exports', game: game.name, profile, toolchain: `${toolchain.name} (${toolchain.version})`, seed: seed || null, bytes: total, ceiling: game.ceiling, recorded: recorded ? recorded.total + recorded.grow.reduce((n, g) => n + g.bytes, 0) : null, source: { rustLines, jsLines, shippedJsLines, buildJsLines } };
  if (argv.includes('--bytes')) Object.assign(result, byteTable);
  console.log(JSON.stringify(result));
  return { game, dist };
}

if (import.meta.main) {
  if (process.argv.some(arg => arg === '--help' || arg === '-h')) console.log(`usage: bun game/web/build.mjs --game <${Object.keys(games).join(' | ')} | the directory of a page.mjs> [--development] [--toolchain stable|nightly] [--check [--store]] [--bytes] [--record] [--serve]`);
  else {
    const { game, dist } = await build();
    if (process.argv.includes('--serve')) console.log(`${game.title}: http://127.0.0.1:${serve(8000, dist).port}`);
  }
}
