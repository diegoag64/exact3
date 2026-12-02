import '../../web/bun-pin.mjs';
import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { mkdtemp, readFile, rm, symlink, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { startServer } from './serve.mjs';
import { summarize, markdown } from './report.mjs';
import savedGaps from './fixtures/worker-gaps.json';

const sample = () => ({
  startMs:0, elapsedMs:128, game: 'drift', device: { model: 'desktop' }, firstFrameMs: 150, pageResolutionMs: 1, workerResolutionMs: 1,
  ticks: [{ms: 0, n: 2, input: true}, {ms: 1, n: 1, input: false}, {ms: 2, n: 1, input: false}],
  frames: [{at:0, ms: 0, submitMs: 1}, {at:16,ms: 1, submitMs: 2}], intervals: [16, 16, 16, 32, 48],
});
test('a coarse timer retains sub-quantum means and reports percentiles at its resolution', () => {
  const row = summarize(sample());
  assert.equal(row.tick.mean, 0.75);
  assert.equal(row.tick.count, 4);
  assert.equal(row.tick.amortised.p50, 1);
  assert.equal(row.tick.amortised.p95, 2);
  assert.equal(row.frame.mean, 0.5);
  const forest = {...sample(), game:'watchfire', trees:64000, carriedLogs:1};
  assert.equal(summarize(forest).trees,64000);
  assert.throws(() => summarize({...forest, carriedLogs:0}), /no logs collected/);
  assert.equal(row.submit.sum, 3);
  assert.equal(row.driverClock.meanIntervalMs, 25.6);
  assert.match(markdown([row]), /Worker quantum ms/);
  assert.throws(() => summarize({...sample(), ticks: []}), /tick samples/);
  assert.throws(() => summarize({...sample(), frames: []}), /frame samples/);
  assert.throws(() => summarize({...sample(), ticks: [{ms: 1, n: 1, input: false}]}), /zero ticks with input/);
});

const builds = times => times.map(at => ({at, ms: 1, submitMs: 1}));

test('a steady driver clock exposes late worker frame builds and both historical shares', () => {
  const reading = {...sample(), intervals: Array(40).fill(10), frames: builds([0, 10, 20, 30, 50, 80, 380])};
  const row = summarize(reading), p = row.workerBuildGaps;
  assert.equal(p.late, 3 / 6);
  assert.equal(p.missed, 2 / 6);
  assert.deepEqual([p.period, p.p50, p.p95, p.longest, p.over100, p.over250], [10, 15, 300, 300, 1, 1]);
  assert.equal(p.rests, null);
  assert.deepEqual(p.through250, {late: 2 / 5, missed: 1 / 5});
  const table = markdown([row]);
  assert.match(table, /Worker frame builds.*presentation unobserved/i);
  assert.doesNotMatch(table, /page animation|page shares|page callbacks|page quantum|driver.s clock/i);
  assert.match(table, /50% \/ 33.33%.*40% \/ 20%/);
});

test('only the gap following a reported rest leaves the late-share denominator', () => {
  const frames = builds([0, 10, 20, 30, 45, 70, 322, 623]);
  for (const f of frames) f.restAfter = [45, 322, 623].includes(f.at);
  const p = summarize({...sample(), frames}).workerBuildGaps;
  assert.deepEqual([p.period, p.p50, p.p95, p.over100, p.over250, p.longest], [10, 15, 301, 2, 2, 301]);
  assert.deepEqual([p.rests, p.late, p.missed, p.through250], [2, 1/5, 1/5, null]);
  for (const f of frames) f.restAfter = true;
  assert.equal(summarize({...sample(), frames}).workerBuildGaps.late, null);
  assert.match(markdown([summarize({...sample(), frames})]), /\| 7 \| unavailable \| — \| 2 \/ 2 \|/);
  assert.throws(() => summarize({...sample(), frames: builds([0, 20, 10])}), /worker frame timestamps/i);
});

test('gap bins use their centres and strict tail thresholds', () => {
  const reading = {...sample(), workerResolutionMs: 0.005};
  const gaps = frames => summarize({...reading, frames: builds(frames)}).workerBuildGaps;
  assert.equal(gaps([0, 10.125, 20.25, 30.25]).period, 10.25);
  const tied = gaps([0, 10.125, 20.25, 30.25, 40.25, 140.25, 390.25]);
  assert.deepEqual([tied.period, tied.over100, tied.over250], [10, 1, 0]);
  assert.deepEqual(tied.through250, {late: 2/6, missed: 2/6});
  assert.equal(gaps([...Array(19).keys(), 20, 40]).p95, 2);
  assert.equal(gaps([0]), null);
  assert.equal(gaps([0, 0]).late, null);
});

test('the three saved phone rows reproduce the worker gap distributions', () => {
  // Consecutive build starts from the phone, differenced in its 0.005 ms clock steps.
  const expected = {
    drift: [8296, 6.75, 6.985, 9.205, 341, 6, 0, 0, 29.515],
    greybox: [5703, 7.25, 8.475, 14.935, 2492, 50, 9, 5, 260.230],
    'plant-life': [1105, 13.50, 15.305, 32.320, 257, 54, 25, 25, 3810.470],
  };
  for (const [game, figures] of Object.entries(expected)) {
    const gaps = savedGaps[game];
    let at = 0;
    const frames = builds([0, ...gaps.map(steps => (at += steps) / 200)]);
    const p = summarize({...sample(), game, workerResolutionMs: 0.005, frames}).workerBuildGaps;
    const [count, period, median, p95, late, missed, over100, over250, longest] = figures;
    assert.equal(gaps.length, count);
    assert.deepEqual([p.binMs, p.period, +p.p50.toFixed(3), +p.p95.toFixed(3)], [0.25, period, median, p95]);
    assert.deepEqual([p.over100, p.over250, +p.longest.toFixed(3)], [over100, over250, longest]);
    assert.deepEqual([p.late, p.missed], [late/count, missed/count]);
    assert.deepEqual(p.through250, {late: (late-over250)/(count-over250), missed: (missed-over250)/(count-over250)});
  }
});

test('the server isolates a page, confines its assets and appends one record per post', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'phone-page-')), outside = dir + '-outside';
  let server;
  try {
    await writeFile(join(dir, 'index.html'), '<html><script type="module"></script></html>');
    await writeFile(join(dir, 'bytes.json'), JSON.stringify({profile:'release', game:'drift', total:{raw:1}}));
    await writeFile(join(dir, 'worker.mjs'), 'self.delivered = true;');
    await writeFile(outside, 'other page'); await symlink(outside, join(dir, 'sibling'));
    server = await startServer({page:dir, out:dir + '-readings', port:0});
    const get = path => fetch(new URL(path, server.url));
    const index = await get('/');
    assert.equal(index.headers.get('Cross-Origin-Opener-Policy'), 'same-origin');
    assert.equal(index.headers.get('Cross-Origin-Embedder-Policy'), 'require-corp');
    assert.match(await index.text(), /reading.mjs/);
    assert((await (await get('/worker.mjs')).text()).endsWith('self.delivered = true;'));
    const confined = async base => {
      const asset = await fetch(new URL('/sibling',base));
      assert.notEqual(await asset.text(), 'other page', 'outside fixture bytes escaped');
      assert.equal(asset.status,404);
    };
    await confined(server.url);
    const source = await readFile(new URL('./serve.mjs',import.meta.url),'utf8');
    const changed = source.replace("name === '..' || name.startsWith('..' + sep) || ", '');
    assert.notEqual(changed,source);
    const absolute = changed.replace(/from '(\.[^']+)'|import '(\.[^']+)'/g,
      (part,a,b)=>part.replace(a??b,new URL(a??b,import.meta.url).href));
    const mutant = await import('data:text/javascript;base64,'+Buffer.from(absolute).toString('base64'));
    const other = await mutant.startServer({page:dir,out:dir+'-readings',port:0});
    try {
      await assert.rejects(confined(other.url), /outside fixture bytes escaped/);
      await writeFile(outside, '');
      await assert.rejects(confined(other.url), error => error.actual === 200 && error.expected === 404);
    }
    finally {other.stop(true);}
    assert.equal((await get('/..%2f' + outside.split('/').pop())).status, 404);
    const post = (path, key) => fetch(new URL(path,server.url),{method:'POST',headers:{'x-reading-key':key},body:JSON.stringify(sample())});
    assert.equal((await post('/reading','wrong')).status,403);
    const key = new URL(server.launchURL).hash.slice(1);
    assert(key.length>=32);
    const responses = await Promise.all([post('/reading',key),post('/reading',key)]);
    assert.deepEqual(responses.map(r=>r.status).sort(),[201,409]);
    assert.equal((await post('/shown','wrong')).status,403);
    assert.equal((await post('/shown',key)).status,204);
    assert.equal((await post('/shown',key)).status,409);
    assert.equal((await readFile(dir+'-readings','utf8')).trim().split('\n').length,1);
  } finally {
    server?.stop(true);
    for (const path of [dir, outside, dir + '-readings']) await rm(path, {recursive:true, force:true});
  }
});

test('a batched cost establishes only the labelled bounds',()=>{
  for (const [ms,n,verdict] of [[3,1,'under'],[7,2,'not established'],[9,2,'over by the batch rule'],[4,1,'not established']]) {
    const row=summarize({...sample(),workerResolutionMs:0.1,ticks:[{ms,n,input:true}]});
    assert.equal(row.tick.mean,ms/n);
    assert.equal(row.tick.amortised.p95,ms/n);
    assert.equal(row.tick.conservative.p95,ms);
    assert.equal(row.tick.longestCallMs,ms);
    assert.equal(row.tick.callsOverBar,Number(ms>4));
    assert.equal(row.tickBarVerdict,verdict);
    const table=markdown([row]);
    for (const term of ['amortised','conservative','worker frame builds/s','host start-up','module frame call','first returning submit']) assert(table.toLowerCase().includes(term));
  }
});
test('overlapping startup work is counted once and missing time is unattributed',()=>{
  const row=summarize({...sample(),firstFrameMs:100,startup:{
    documentResponseEnd:10, workerStart:15, moduleFetch:{start:20,end:60,transferSize:123},
    adapter:{start:17,end:40}, device:{start:40,end:70}, firstTick:110, firstSubmit:85, hostStamp:100
  }});
  const split=row.startup.intervals;
  assert.equal(split.reduce((n,i)=>n+i.ms,0),100);
  assert.equal(split.filter(i=>i.label==='unattributed').reduce((n,i)=>n+i.ms,0),37);
  assert(split.some(i=>i.label.includes('module') && i.label.includes('device')));
  assert.match(markdown([row]),/123 B/);
  assert.match(markdown([summarize(sample())]),/unattributed/);
});

test('the instrument exposes only the supported phone driver and loopback server', async () => {
  assert.equal(await Bun.file(join(import.meta.dir, 'ios.mjs')).exists(), false);
  const result = Bun.spawnSync([process.execPath, join(import.meta.dir, 'serve.mjs'), '--cert', 'unused']);
  assert.match(result.stderr.toString(), /unknown option.*cert/i);
});

test('an amortised p95 above the bar is labelled as the batch rule result', () => {
  const calls = [...Array(92).fill({ms: 1, n: 1, input: true}), ...Array(2).fill({ms: 18, n: 4, input: true})];
  const row = summarize({...sample(), ticks: calls, workerResolutionMs: 0.5});
  assert.equal(row.tick.amortised.p95, 4.5);
  assert.match(row.tickBarVerdict, /over.*batch rule/i);
  assert.match(markdown([row]), /over.*batch rule/i);
});

test('startup labels name the measured navigation and worker endpoints', () => {
  const row = summarize({...sample(), startup: {documentResponseEnd: 10, workerStart: 20}});
  assert.equal(row.startup.intervals[0].label, 'navigation to response end');
  const table = markdown([row]);
  assert.match(table, /worker prelude entry \/ first tick/i);
  assert.doesNotMatch(table, /worker start/i);
});
