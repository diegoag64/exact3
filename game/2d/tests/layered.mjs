import { assertBunVersion } from '../../web/bun-pin.mjs';
assertBunVersion();
// The layered example in a page (LLP 1183.006 §6, lane 0): the script's frames, built as
// wasm, must be the frames a window builds natively, byte for byte; the ring must run
// them and draw what the native executor drew, within a band of two levels; and the
// hostile layer commands must be refused by the device's validation with the codes
// the native validation gives. Seeds (`--seed <name>`, `--seeds` for all): `bound`
// builds the page's frames with another bound, `ring-layer` writes every layer into
// layer zero, `ring-view` views an array as a plain texture.
//
// Usage: bun game/2d/tests/layered.mjs [--seed bound|ring-layer|ring-view | --seeds]
import assert from 'node:assert/strict';
import { copyFile, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { optimizeWasm } from '../../scripts/optimizer.mjs';
import { cargoArtifact } from '../../scripts/artifact.mjs';
const { chromium: choose } = await import('../../../tools/browser/launch.mjs');

const SEEDS = ['bound', 'ring-layer', 'ring-view'];
const seed = process.argv.includes('--seed') ? process.argv[process.argv.indexOf('--seed') + 1] : '';
assert(!seed || SEEDS.includes(seed), `unknown seed ${seed}; fix: name one of ${SEEDS.join(', ')}`);
if (process.argv.includes('--seeds')) {
  for (const name of SEEDS) {
    const child = Bun.spawn([process.execPath, import.meta.path, '--seed', name], { stdout: 'pipe', stderr: 'pipe' });
    const [out, status] = [await new Response(child.stdout).text(), await child.exited];
    const refusal = out.split('\n').find(line => line.startsWith('{"refused"'));
    assert(status === 1 && refusal, `seed ${name} was not refused: ${out}`);
    console.log(JSON.stringify({ seed: name, ...JSON.parse(refusal) }));
  }
  process.exit(0);
}

const env = { ...process.env, CARGO_BUILD_JOBS: process.env.CARGO_BUILD_JOBS ?? '4' };
async function run(args, more = {}) {
  const child = Bun.spawn(args, { stdout: 'inherit', stderr: 'inherit', env: { ...env, ...more } });
  assert.equal(await child.exited, 0, args.join(' '));
}
const dist = resolve('game/target/layered'), record = `${dist}/native.json`;
await rm(dist, { recursive: true, force: true });
await mkdir(`${dist}/shared`, { recursive: true });
await run(['cargo', 'test', '-q', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-2d', '--test', 'layers', 'layered'], { LAYERED_RECORD: record });
const compilerPath = await cargoArtifact(['build', '-q', '--release', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-2d', '--example', 'layered_wasm', '--target', 'wasm32-unknown-unknown'], { name: 'layered_wasm', kind: 'example', extension: 'wasm' }, { env });
// The ring with the device's shared validation, as a development page has it.
const ringTarget = resolve('gpu/target/ring-development');
const ringPath = await cargoArtifact(['build', '-q', '--manifest-path', 'gpu/Cargo.toml', '-p', 'exact-gpu-ring-fixture', '--release', '--target', 'wasm32-unknown-unknown', '--locked'], { name: 'exact_gpu_ring_fixture', kind: 'cdylib', extension: 'wasm' }, { env: { ...env, CARGO_TARGET_DIR: ringTarget, CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS: 'true' } });
await copyFile(ringPath, `${dist}/fixture.wasm`);
await copyFile(compilerPath, `${dist}/layered.wasm`);
await writeFile(`${dist}/layered-optimized.wasm`, await optimizeWasm(compilerPath, false));
for (const name of ['command-reader.mjs', 'reply-schema.mjs', 'page.mjs']) await copyFile(`gpu/ring/${name}`, `${dist}/${name}`);
await copyFile('gpu/web/shared/replies.mjs', `${dist}/shared/replies.mjs`);
let ring = await readFile('gpu/ring/ring.mjs', 'utf8');
const mutate = (from, to) => { assert(ring.includes(from), `the seed ${seed} matches nothing`); ring = ring.replace(from, to); };
if (seed === 'ring-layer') mutate('origin:{x:c.region.x,y:c.region.y,z:c.layer}', 'origin:{x:c.region.x,y:c.region.y,z:0}');
if (seed === 'ring-view') mutate("t.desc.layers?{dimension:'2d-array'}:undefined", 'undefined');
await writeFile(`${dist}/ring.mjs`, ring);
await writeFile(`${dist}/index.html`, '<!doctype html><meta charset="utf-8"><canvas id="target" width="64" height="64"></canvas>');
await writeFile(`${dist}/check.mjs`, `import { make, decodeReplies } from './page.mjs';
const tick = () => new Promise(requestAnimationFrame);
const fnv = bytes => { let h = 0xcbf29ce484222325n; for (const b of bytes) h = BigInt.asUintN(64, (h ^ BigInt(b)) * 0x100000001b3n); return h.toString(16).padStart(16, '0'); };
function framesAt(memory, at) {
  const view = new DataView(memory.buffer), end = at + 4 + view.getUint32(at, true), out = [];
  for (at += 4; at < end; at += 4 + view.getUint32(at, true)) out.push(new Uint8Array(memory.buffer, at + 4, view.getUint32(at, true)).slice());
  return out;
}
async function answers(device, id, wanted) {
  const got = [], end = performance.now() + 20000;
  while (performance.now() < end) {
    await tick();
    for (const r of decodeReplies(device.poll())) if (r.submission === id) got.push(r.body);
    if (got.some(b => b.name === 'Refused' || b.name === 'Fault') || wanted.every(name => got.some(b => b.name === name))) return got;
  }
  throw Error('the ring did not answer frame ' + id);
}
export async function layered(bound, module) {
  const { instance } = await WebAssembly.instantiate(await (await fetch('./' + module + '.wasm')).arrayBuffer(), {});
  const { memory, layered_frames, layered_hostile } = instance.exports;
  const frames = framesAt(memory, layered_frames(bound)), hostile = framesAt(memory, layered_hostile());
  const device = await make(document.querySelector('#target'));
  const out = { frames: frames.map(fnv), answers: [], refusals: [], picture: null };
  let id = 1n;
  for (const [i, bytes] of frames.entries()) {
    device.submit(id, bytes);
    const replies = await answers(device, id, i === frames.length - 1 ? ['Committed', 'Readback'] : ['Committed']);
    out.answers.push(replies.map(b => b.name === 'Refused' ? 'Refused: ' + b.refusal?.reason : b.name === 'Fault' ? 'Fault: ' + b.reason : b.name).join(', '));
    const read = replies.find(b => b.name === 'Readback');
    if (read) out.picture = [...read.bytes];
    id++;
  }
  for (const bytes of hostile) {
    device.submit(id, bytes);
    const refused = (await answers(device, id, [])).find(b => b.name === 'Refused');
    out.refusals.push(refused ? [refused.refusal.command_index, refused.refusal.reason] : null);
    id++;
  }
  return out;
}
`);
const native = JSON.parse(await readFile(record, 'utf8'));
const server = Bun.serve({
  port: 0, hostname: '127.0.0.1',
  async fetch(request) {
    const path = new URL(request.url).pathname, file = resolve(dist, '.' + (path === '/' ? '/index.html' : path));
    if (!file.startsWith(dist + '/') || !(await Bun.file(file).exists())) return new Response('', { status: 404 });
    const type = file.endsWith('.wasm') ? 'application/wasm' : file.endsWith('.mjs') ? 'text/javascript' : 'text/html';
    return new Response(Bun.file(file), { headers: { 'Content-Type': type } });
  },
});
const selected = choose({ needs: ['gpu'] });
assert(!selected.unavailable, selected.unavailable);
const { chromium } = await import('playwright-core');
const browser = await chromium.launch({ executablePath: selected.executable, headless: true, args: ['--enable-unsafe-webgpu'] });
let exit = 0;
try {
  for (const module of ['layered', 'layered-optimized']) {
    const page = await browser.newPage();
    const errors = [];
    page.on('pageerror', e => errors.push(e.message));
    await page.goto(`http://127.0.0.1:${server.port}/`);
    const found = await page.evaluate(async ({ bound, module }) => (await import('./check.mjs')).layered(bound, module), { bound: seed === 'bound' ? 1024 : 2048, module });
    assert.deepEqual(errors, []);
    const failures = [];
    if (JSON.stringify(found.frames) !== JSON.stringify(native.frames)) failures.push(`the page's frames ${found.frames} are not the window's ${native.frames}`);
    for (const [i, answer] of found.answers.entries()) if (!answer.split(', ').includes('Committed') || /Refused|Fault/.test(answer)) failures.push(`the ring answers frame ${i}: ${answer}`);
    if (JSON.stringify(found.refusals) !== JSON.stringify(native.refusals)) failures.push(`the ring refuses ${JSON.stringify(found.refusals)} where native validation refuses ${JSON.stringify(native.refusals)}`);
    let band = null;
    if (found.picture) {
      band = Math.max(...found.picture.map((value, i) => Math.abs(value - native.picture[i])));
      if (found.picture.length !== native.picture.length || band > 2) failures.push(`the ring's picture is ${band} levels from the native executor's`);
      const lit = native.picture.filter((v, i) => i % 4 < 3 && v > 0).length;
      if (lit < 1000) failures.push(`the native picture is nearly empty (${lit} lit channels)`);
    } else failures.push('the ring read no picture back');
    if (failures.length) { console.log(JSON.stringify({ refused: failures[0], failures })); exit = 1; }
    else console.log(JSON.stringify({ layered: 'PASS', module, frames: found.frames.length, refusals: found.refusals.length, band, chromium: browser.version() }));
    await page.close();
  }
} finally {
  await browser.close();
  server.stop(true);
}
process.exit(exit);
