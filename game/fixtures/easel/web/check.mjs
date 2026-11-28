// Easel's browser check (LLP 1183.006 §3 laws 2 and 9, on a page and in a window):
// the page's uploads of `start` and its frames from the first shown equal the window's, digest for digest, for
// the same records and the same script, and a window whose host hands the device its
// own decode of the picture is refused; a save loaded after ticks gives the window's
// hash; a device lost while a record is on its way is recovered before the first
// frame; each record a host must refuse stops the page's start with its code, and a
// development page that takes a record whatever its digest (the seed) is caught; and
// a bake whose tile atlas lost cells starts and draws the ground's other tiles as the
// placeholder, as a development window does, and draws it, read from the canvas's
// pixels, once a save made with the whole bake is loaded.
// `bun game/fixtures/easel/web/check.mjs [--toolchain nightly|stable|development]`.
import { assertBunVersion } from '../../../web/bun-pin.mjs';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFile, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { serve } from '../../../web/build.mjs';
import { call } from '../../../web/tests/browser.mjs';
import { Steps, limits } from '../../../web/tests/steps.mjs';
import { Owner } from '../../../scripts/check-owner.mjs';
import { ownedDirectory, ownedProcess, ownedServer, reportCleanup } from '../../../scripts/check-resources.mjs';

assertBunVersion();
const { chromium: choose } = await import('../../../../tools/browser/launch.mjs');

const owner = new Owner();

const TICKS = 24, sha = bytes => createHash('sha256').update(bytes).digest('hex');
const BUILDS = { nightly: [], stable: ['--toolchain', 'stable'], development: ['--development'] };
const CASES = { digest: 'E0835', truncated: 'E0835', absent: 'E0837', version: 'E0823', bytes: 'E0836', border: 'E0836', grid: 'E0836', rect: 'E0829', place: 'E0832' };
// Served before the worker: it loses the device as `spec` says. `fetch`: as the
// first record is fetched, answering that fetch late, so the loss lands while the
// record is on its way. `bound`: arrival's bytes a step, where the page can set it
// (a development page). `before`: at the start of that step of arrival, counted
// from one. `opened`: once the step that ends arrival returns. `draws`: as those
// frames are made, counted from one, the submission going to the lost device.
// `always`: as every frame is made.
// `throws`: at those frames' submission, which throws as the device's does once
// its loss is seen. `pipeline`: once the first device's pipelines are made and the
// queue has answered after them (the frame's other checks with it), the first is
// refused as the device is lost, before the device's notice of the loss.
const LOSES = spec => `{const spec=${JSON.stringify(spec)},made=[],lose=()=>made.at(-1).destroy();
const ask=GPUAdapter.prototype.requestDevice;GPUAdapter.prototype.requestDevice=async function(...a){const d=await ask.apply(this,a);made.push(d);return d;};
const make=GPUDevice.prototype.createRenderPipelineAsync,asked=[];GPUDevice.prototype.createRenderPipelineAsync=function(...a){
const made0=make.apply(this,a);if(!spec.pipeline||this!==made[0])return made0;asked.push(made0);if(asked.length>1)return made0;
return made0.then(async()=>{await Promise.allSettled(asked);await this.queue.onSubmittedWorkDone();lose();throw new GPUPipelineError('the device was lost',{reason:'internal'});});};
const get=self.fetch;self.fetch=async(url,...rest)=>{if(spec.fetch&&String(url).includes('/assets/records/')&&made.length===1){lose();await new Promise(r=>setTimeout(r,300));}return get(url,...rest);};
const Instance=WebAssembly.Instance;WebAssembly.Instance=function(m,i){const e=new Instance(m,i).exports;if(!e.arrived)return{exports:e};
let steps=0,frames=0,opened=false;const x={...e};
x.shelve=p=>{const r=e.shelve(p);if(!r&&spec.bound&&e.layer_bound)e.layer_bound(p,spec.bound);return r;};
x.advance=(p,n)=>{const was=e.arrived(p);if(!was&&++steps===spec.before)lose();const r=e.advance(p,n);if(!was&&e.arrived(p)&&spec.opened&&!opened){opened=true;lose();}return r;};
x.frame=(p,v,f)=>{frames++;if(spec.always||spec.draws?.includes(frames))lose();if(spec.throws?.includes(frames)){lose();throw Error('device lost; recover and rebuild resources; fix: validate a complete frame in the current generation');}return e.frame(p,v,f);};
return{exports:x};};}\n`;
const argv = process.argv, profile = argv.includes('--toolchain') ? argv[argv.indexOf('--toolchain') + 1] : 'nightly';
async function run(args, env = {}) {
  const entry = ownedProcess(owner, args, { stdio: ['ignore', 'pipe', 'inherit'], env: { ...process.env, CARGO_BUILD_JOBS: '4', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0', ...env } });
  const child = await entry.ready;
  let out = '';
  for await (const chunk of child.stdout) out += chunk;
  assert.equal(await child.exited, 0, args.join(' '));
  await owner.release(entry);
  return out;
}
/** The window's frames, whole and encoded, for the page's script: each upload of `start`, the first shown, and one at phase 1 after `TICKS`. */
async function windowFrames(baked, [width, height], ratio, seed) {
  const directory = ownedDirectory(owner, join(tmpdir(), 'easel-window-'));
  const dir = await directory.ready, script = join(dir, 'script'), frames = join(dir, 'frames');
  await writeFile(script, '0 draw 1\n');
  const hash = await run(['cargo', 'run', '-q', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-easel', '--', '--held', '--input', script, '--ticks', String(TICKS),
    '--size', `${width}x${height}`, '--scale', String(ratio), '--frames', frames, '--hash', ...(seed ? ['--seed', seed] : [])], { EASEL_BAKED: baked });
  const bytes = await readFile(frames), found = [];
  for (let at = 0; at < bytes.length;) { const n = bytes.readUInt32LE(at); found.push(sha(bytes.subarray(at + 4, at + 4 + n))); at += 4 + n; }
  await owner.release(directory);
  return { frames: found, hash: hash.trim() };
}
const steps = new Steps('', owner), started = performance.now();
let dist, cases;
let server, seeded, answer = null, loses = null;
/** Serves `root`: a case's records and catalogue from its directory, the worker after `LOSES` when asked. */
const served = async root => {
  const ticket = ownedServer(owner, () => serve(0, root, async path => {
    if (loses && path === '/worker.mjs') return new Response(LOSES(loses) + await Bun.file(join(root, 'worker.mjs')).text(), { headers: { 'Content-Type': 'text/javascript' } });
    if (!answer || !path.startsWith('/assets/')) return null;
    const file = Bun.file(join(cases, answer, path.slice('/assets/'.length)));
    return await file.exists() ? new Response(file) : new Response('Not found', { status: 404 });
  }));
  const server = await ticket.ready;
  return { port: server.port, stop: () => owner.release(ticket) };
};
// The bound a development page writes `start` by, a quarter of the keeper's sheet;
// and the losses around arrival's end, given the steps an unlost start takes.
const BOUND = { bound: 1024 };
const AROUND = steps => ({
  before: { ...BOUND, before: steps }, opened: { ...BOUND, opened: true }, thrown: { ...BOUND, throws: [1] },
  drawn: { ...BOUND, draws: [1] }, twice: { ...BOUND, draws: [1, 2] }, 'twice thrown': { ...BOUND, draws: [1], throws: [2] }, later: { ...BOUND, draws: [2] },
  pipeline: { ...BOUND, pipeline: true },
});
/** Starts a held page served at `origin` whose worker loses the device as `spec` says, then runs `then`: the steps its start's uploads took, and the canvas as shown, by digest. */
async function presented(browser, origin, spec, then) {
  loses = spec;
  const page = await browser.newPage();
  try {
    await page.goto(`${origin}/index.html?held`);
    const steps = await page.evaluate(() => window.game.then(() => document.querySelector('canvas').dataset.uploads.split(',').length, e => String(e)));
    if (typeof steps === 'string') return { error: steps };
    if (then) await then(page);
    return { steps, shown: sha(await page.locator('canvas').screenshot()) };
  } finally {
    loses = null;
    await page.close();
  }
}
/** A held page's draw that loses the device, and the draw after its recovery: nothing shown by the first, which a draw made before the loss is seen refuses. */
async function redraw(page) {
  const lost = await call(page, 'draw', 1);
  assert.equal(lost, undefined, `the lost draw gave what it did not show: ${JSON.stringify(lost)?.slice(0, 120)}`);
  for (let tries = 0; ; tries++) {
    try { return await call(page, 'draw', 1); } catch (error) { if (tries === 20 || !/device lost/.test(error)) throw error; }
  }
}
/**
 * The canvas's pixels, as shown: for each of the ground's eight tiles (a unit
 * each, from four units left of the middle, the row six units down in a view
 * fourteen units tall), the nine about its middle; and one where nothing is drawn.
 */
async function groundPixels(page) {
  const png = await page.locator('canvas').screenshot();
  return page.evaluate(async b64 => {
    const blob = await (await fetch(`data:image/png;base64,${b64}`)).blob();
    const bitmap = await createImageBitmap(blob, { colorSpaceConversion: 'none', premultiplyAlpha: 'none' });
    const { width, height } = bitmap, canvas = new OffscreenCanvas(width, height), g = canvas.getContext('2d');
    g.drawImage(bitmap, 0, 0);
    const at = (x, y) => [...g.getImageData(Math.floor(x), Math.floor(y), 1, 1).data];
    const unit = height / 14, cells = [];
    for (let x = -4; x < 4; x++) {
      const [cx, cy] = [width / 2 + (x + 0.5) * unit, height / 2 + 5.5 * unit], nine = [];
      for (const dy of [-1, 0, 1]) for (const dx of [-1, 0, 1]) nine.push(at(cx + dx, cy + dy));
      cells.push(nine);
    }
    return { cells, empty: at(width - 3, height - 3) };
  }, png.toString('base64'));
}
/** Each case started on the page served at `origin`: what its start came to. */
async function starts(browser, origin) {
  const came = {};
  for (const name of Object.keys(CASES)) {
    answer = name;
    const page = await browser.newPage();
    await page.goto(`${origin}/index.html?held`);
    came[name] = await page.evaluate(() => window.game.then(() => 'started', e => String(e)));
    await page.close();
  }
  answer = null;
  return came;
}
const outcome = await owner.run(async () => {
  const directory = await ownedDirectory(owner, resolve('game/fixtures/easel/web/dist/run-')).ready;
  dist = join(directory, 'delivery');
  cases = join(directory, 'cases');
  assert(Object.hasOwn(BUILDS, profile), `unknown profile ${profile}; fix: pass --toolchain ${Object.keys(BUILDS).join(', --toolchain ')}`);
  await steps.step('build', 'the page and its bake', limits.build * 3, () => run([process.execPath, 'game/web/build.mjs', '--game', 'easel', ...BUILDS[profile]], { GAME_WEB_DIST: dist }));
  await run(['cargo', 'run', '-q', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-easel', '--example', 'hostile', '--', join(dist, 'assets'), cases]);
  // The seed of the losses, in a development page: a rebuild that leaves the gate open.
  const open = join(directory, 'open');
  if (profile === 'development') await steps.step('build', 'the seeded page', limits.build * 3, () => run([process.execPath, 'game/web/build.mjs', '--game', 'easel', '--development', '--seed', 'rebuild-gate-open'], { GAME_WEB_DIST: open }));
  server = await served(dist);
  const origin = `http://127.0.0.1:${server.port}`, selected = choose({ needs: ['gpu'] });
  assert(!selected.unavailable, selected.unavailable);
  const browser = await steps.launch(selected.executable, profile);
  const result = await steps.group(`${profile}.check`, async () => {
    const page = await browser.newPage();
    await page.goto(`${origin}/index.html?held`);
    await page.evaluate(() => window.game);
    const [first, uploads] = await page.evaluate(() => ['first', 'uploads'].map(k => document.querySelector('canvas').dataset[k]));
    const size = await page.evaluate(() => { const b = document.querySelector('canvas').getBoundingClientRect(); return { size: [b.width, b.height], ratio: devicePixelRatio }; });
    const world = await call(page, 'advance', TICKS), later = await call(page, 'draw', 1);
    await page.close();
    const shown = [...uploads.split(','), first, later.digest], baked = join(dist, 'assets');
    const window = await windowFrames(baked, size.size, size.ratio);
    assert.deepEqual(window.frames, shown, `${profile}: the window's frames differ from the page's: ${JSON.stringify({ window, page: shown })}`);
    // A tick read the frames the bake counted: one hash on both hosts.
    assert.equal(world.hash, window.hash, `${profile}: the page's world differs from the window's`);
    // A save loaded after ticks: the facts it names are supplied with it.
    const saving = await browser.newPage();
    await saving.goto(`${origin}/index.html?held`);
    await saving.evaluate(() => window.game);
    await call(saving, 'advance', 10);
    const save = await call(saving, 'save');
    await call(saving, 'advance', 5); await call(saving, 'load', save);
    const loaded = await call(saving, 'advance', TICKS - 10);
    await saving.close();
    assert.equal(loaded.hash, window.hash, `${profile}: a save loaded after ticks gives another world`);
    // A device lost while the record is on its way: the page starts, in the device's next generation, and draws what it drew.
    loses = { fetch: true };
    const lossy = await browser.newPage();
    await lossy.goto(`${origin}/index.html?held`);
    const recovered = await lossy.evaluate(() => window.game.then(() => document.querySelector('canvas').dataset.first, e => String(e)));
    const rebuilt = await call(lossy, 'advance', TICKS).then(() => call(lossy, 'draw', 1)).catch(e => ({ error: String(e) }));
    await lossy.close();
    loses = null;
    assert(/^[0-9a-f]{64}$/.test(recovered), `${profile}: a device lost while a record was fetched stopped the start: ${recovered}`);
    assert.notEqual(recovered, first, `${profile}: the device was not lost, or not rebuilt in its next generation`);
    assert.deepEqual([rebuilt.hash, rebuilt.report], [later.hash, later.report], `${profile}: the rebuilt page draws otherwise: ${JSON.stringify(rebuilt).slice(0, 200)}`);
    // The seed: a host that hands the device its own decode of the file.
    const decoded = await windowFrames(baked, size.size, size.ratio, 'DecodesItself');
    assert.notDeepEqual(decoded.frames, shown, `${profile}: the seed DecodesItself draws what the page draws, so law 2 checks nothing`);
    const came = await starts(browser, origin), refused = {};
    for (const [name, code] of Object.entries(CASES)) {
      assert(came[name].includes(code) || came[name].includes(code.slice(1)), `${profile}: the ${name} record started the game or was refused otherwise: ${came[name]}`);
      refused[name] = came[name].slice(0, 160);
    }
    // The seed of the refusal check: a development page that takes a record whatever its bytes hash to starts on the digest case.
    let caught = 'not run: the seed is planted in a development page';
    if (profile === 'development') {
      const dir = join(directory, 'seeded');
      await run([process.execPath, 'game/web/build.mjs', '--game', 'easel', '--development', '--seed', 'digest-unchecked'], { GAME_WEB_DIST: dir });
      seeded = await served(dir);
      caught = (await starts(browser, `http://127.0.0.1:${seeded.port}`)).digest;
      assert.equal(caught, 'started', `${profile}: the seed DigestUnchecked did not start the page on another record's bytes, so the digest check is not what refuses it: ${caught}`);
    }
    return { frames: shown, hash: world.hash, loaded: loaded.hash, recovered, refused, seed: caught, size, first };
  });
  const shrunk = await steps.group(`${profile}.shrunk`, async () => {
    const { size, first } = result;
    // A save made with the whole bake, for the shrunk one to load.
    const whole = await browser.newPage();
    await whole.goto(`${origin}/index.html?held`);
    await whole.evaluate(() => window.game);
    await call(whole, 'advance', 3);
    const save = await call(whole, 'save');
    await whole.close();
    // A tile past a sheet baked again smaller (law 9): the page starts and draws the
    // placeholder, its uploads and first frame the window's for the same bake; and
    // once the save is loaded, the canvas holds the placeholder where those tiles are.
    answer = 'shrunk';
    const small = await browser.newPage();
    await small.goto(`${origin}/index.html?held`);
    const smallStart = await small.evaluate(() => window.game.then(() => 'started', e => String(e)));
    const smallShown = smallStart === 'started' ? await small.evaluate(() => ['uploads', 'first'].map(k => document.querySelector('canvas').dataset[k])) : ['', ''];
    let tiles = null;
    if (smallStart === 'started') {
      await call(small, 'load', save);
      await call(small, 'draw', 1);
      tiles = await groundPixels(small);
    }
    await small.close();
    answer = null;
    assert.equal(smallStart, 'started', `${profile}: a tile past a sheet baked again smaller stopped the page: ${smallStart}`);
    // The ground's tiles 1 to 4, twice: the shrunk sheet has cells for 1 and 2. A
    // development page draws the others magenta; a delivery, nothing.
    const marked = profile === 'development' ? [255, 0, 255, 255] : tiles.empty;
    const past = tiles.cells.filter((_, x) => x % 4 >= 2), within = tiles.cells.filter((_, x) => x % 4 < 2);
    assert(past.flat().every(p => p.join() === marked.join()), `${profile}: a loaded tile past the sheet is not the placeholder: ${JSON.stringify({ past, marked })}`);
    assert(within.flat().every(p => p.join() !== marked.join() && p.join() !== tiles.empty.join()), `${profile}: a loaded tile within the sheet is not drawn: ${JSON.stringify(within)}`);
    // The window is a development build, whose placeholder is marked: its frames are a
    // development page's, and a delivery's uploads.
    const smallWindow = await windowFrames(join(cases, 'shrunk'), size.size, size.ratio), smallFrames = [...smallShown[0].split(','), smallShown[1]];
    const compared = profile === 'development' ? smallFrames.length : smallFrames.length - 1;
    assert.deepEqual(smallWindow.frames.slice(0, compared), smallFrames.slice(0, compared), `${profile}: the shrunk bake draws otherwise on the page than in the window`);
    assert.notDeepEqual(smallFrames.at(-1), first, `${profile}: the shrunk bake draws what the whole one does`);
    return smallFrames.at(-1);
  });
  const losses = await steps.group(`${profile}.losses`, async () => {
    // Losses around the moment `start` is whole, each page's first frame shown read
    // back against an unlost page's under the same bound.
    const reference = await presented(browser, origin, BOUND), around = {};
    assert(/^[0-9a-f]{64}$/.test(reference.shown), `${profile}: the unlost page did not start: ${JSON.stringify(reference)}`);
    assert(profile !== 'development' || reference.steps > 2, `${profile}: the bound did not write start in several steps: ${reference.steps}`);
    for (const [name, spec] of Object.entries(AROUND(reference.steps))) {
      around[name] = await presented(browser, origin, spec, name === 'later' ? redraw : null).catch(e => ({ error: String(e).slice(0, 200) }));
    }
    // A device lost at every draw ends the start in a refusal: it does not recover for ever.
    const spun = await presented(browser, origin, { ...BOUND, always: true }).catch(e => ({ error: String(e).slice(0, 200) }));
    assert.match(String(spun.error), /lost five times/, `${profile}: a device lost at every draw did not end in its refusal: ${JSON.stringify(spun).slice(0, 200)}`);
    const differ = Object.entries(around).filter(([, seen]) => seen.shown !== reference.shown);
    assert.deepEqual(differ, [], `${profile}: a device lost around arrival's end shows another first frame: ${JSON.stringify(differ)}`);
    let gate = 'not run: the seed is planted in a development page';
    if (profile === 'development') {
      const opened = await served(open), seen = await presented(browser, `http://127.0.0.1:${opened.port}`, AROUND(reference.steps).before);
      await opened.stop();
      assert.notEqual(seen.shown, reference.shown, `${profile}: the seed RebuildLeavesGateOpen shows start whole, so the losses check nothing: ${JSON.stringify(seen)}`);
      gate = 'refused';
    }
    return { around: Object.keys(around), steps: reference.steps, gate };
  });
  await steps.close(profile);
  console.log(JSON.stringify({ status: 'PASS', game: 'easel', profile, ...result, shrunk, losses, elapsedMs: Math.round(performance.now() - started) }));
});
reportCleanup(outcome);
process.exit(outcome.status);
