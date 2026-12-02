import '../../web/bun-pin.mjs';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { loadavg } from 'node:os';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { suiteBrowser } from '../../../tools/browser/launch.mjs';
import { startServer } from './serve.mjs';
import { summarize } from './report.mjs';

const {values} = parseArgs({options: Object.fromEntries(['page', 'out', 'engine', 'trees', 'seed'].map(k => [k, {type:'string'}]))});
const {page:directory, out, engine = 'chromium', trees = '10000', seed} = values;
assert(!seed || ['no-wrap', 'no-move'].includes(seed));
const device = {model:'desktop ' + engine, load:loadavg()};
const server = await startServer({page:directory, out, port:0, device});
const browser = await suiteBrowser(engine, engine === 'chromium' ? {needs:['gpu'], args:['--enable-unsafe-webgpu']} : {});
try {
  const context = await browser.newContext({viewport:{width:960, height:760}});
  if (seed) await context.route(seed === 'no-wrap' ? '**/worker.mjs' : '**/reading.mjs', async route => {
    const reply = await route.fetch(), source = await reply.text();
    const edited = seed === 'no-wrap' ? source.replace('return wrapped;', 'return original;') : source.replace('await change(step);', 'await change([]);');
    assert.notEqual(edited, source);
    await route.fulfill({response:reply, body:edited});
  });
  const page = await context.newPage();
  page.on('pageerror', error => console.error(error.message));
  const address = new URL(server.launchURL);
  address.searchParams.set('trees',trees);
  await page.goto(address.href);
  await page.waitForFunction(() => document.querySelector('#phone-result')?.dataset.done, undefined, {timeout:150000});
  assert.equal(await page.locator('#phone-result').textContent(), 'reading posted');
  const reading = JSON.parse((await readFile(out, 'utf8')).trim().split('\n').at(-1));
  const expected = createHash('sha256').update(await readFile(join(directory,'fixture.wasm'))).digest('hex');
  assert.equal(reading.isolated, true);
  assert(reading.adapter && reading.wasmMemoryBytes.every(n => n > 0));
  assert(reading.canvas.pixels.every(n => n > 0) && reading.canvas.ratio > 0);
  assert.equal(reading.wasmSha256, expected, 'digest of the delivered response used for instantiation');
  assert(reading.elapsedMs >= 60000 && reading.intervals.length > 0);
  assert(Math.abs(reading.intervals.reduce((n, ms) => n + ms, 0) - reading.elapsedMs) < 0.01);
  if (seed) {
    assert.throws(() => summarize(reading), seed === 'no-wrap' ? /tick samples/ : /zero ticks with input/);
    console.log('refused ' + seed);
  } else {
    const row = summarize(reading);
    assert.equal(row.route, 'complete', 'repeat the incomplete route; the saved reading lists its missed slots');
    assert.equal(row.tick.count, reading.ticks.reduce((n, t) => n + t.n, 0));
    assert.equal(row.frame.sum, reading.frames.reduce((n, f) => n + f.ms, 0));
    assert.equal(row.tick.mean, reading.ticks.filter(t => t.n).reduce((n,t) => n + t.ms, 0) / row.tick.count);
    // A nearest-rank observation has fewer than 95% strictly below it and at
    // least 95% at or below it. Check that rank directly against the raw calls.
    const measured=reading.frames.map(f=>f.ms);
    assert(measured.filter(ms=>ms<row.frame.rawP95).length < 0.95*measured.length);
    assert(measured.filter(ms=>ms<=row.frame.rawP95).length >= 0.95*measured.length);
    assert.equal(row.frame.p95, Math.max(row.frame.resolution,Math.round(row.frame.rawP95/row.frame.resolution)*row.frame.resolution));
    const marks=row.startup.marks;
    for(const t of [marks.documentResponseEnd,marks.workerStart,marks.adapter?.start,marks.adapter?.end,marks.device?.start,
      marks.device?.end,marks.moduleFetch?.start,marks.moduleFetch?.end,marks.firstTick,marks.firstSubmit]) assert(Number.isFinite(t),'missing startup timestamp');
    assert(marks.moduleFetch.transferSize>0);
    assert(Math.abs(row.startup.intervals.reduce((n,i)=>n+i.ms,0)-row.hostStartupMs)<0.001);
    console.log(JSON.stringify(row));
  }
} finally {
  await browser.close();
  await browser.browser.close();
  server.stop(true);
}
