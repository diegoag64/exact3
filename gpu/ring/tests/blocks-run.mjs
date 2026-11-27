import { assertBunVersion } from '../../../game/web/bun-pin.mjs';
assertBunVersion();
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { settings, workloads, statistics, verdict, addDeferred } from './blocks.mjs';

const record = process.argv.includes('--record');
export const runtimeIdentity = runtime => Object.fromEntries(Object.entries(runtime).map(([name, files]) => [name, files.map(({file, raw, sha256}) => ({file, raw, sha256}))]));
export function sameRuntime(runtime, recorded) { assert.deepEqual(runtimeIdentity(runtime), runtimeIdentity(recorded), 'runtime raw bytes or digest changed'); }
export async function treeStatus() {
  const p = Bun.spawn(['git', 'status', '--porcelain=v1', '--untracked-files=all'], {stdout:'pipe', stderr:'inherit'});
  const status = await new Response(p.stdout).text(); assert.equal(await p.exited, 0); return status;
}
export function unchangedTree(before, after) { assert.equal(after, before, 'plain check changes git status'); }
const prefix = record ? 'gpu/ring/measurement-fix2' : 'gpu/ring/dist/measurement-fix2';
async function traceEnd(cdp) {
  const completed = new Promise(resolve => cdp.once('Tracing.tracingComplete', resolve));
  await cdp.send('Tracing.end');
  const { stream, dataLossOccurred } = await completed;
  assert(!dataLossOccurred, 'trace data lost; fix: reduce tracing categories');
  let text = '';
  for (;;) { const part = await cdp.send('IO.read', { handle: stream }); text += part.data; if (part.eof) break; }
  await cdp.send('IO.close', { handle: stream });
  const events = JSON.parse(text).traceEvents;
  assert(events.some(e => e.name === 'RunMicrotasks'), `microtask trace absent; fix: enable v8.execute (${[...new Set(events.map(e => e.name))].join(', ')})`);
  return events.filter(e => e.name === 'RunMicrotasks' || e.name?.startsWith('gpuring:'));
}
const readings = (process, name, implementation, field = 'totalUs') => process.blocks.filter(b => b.workload === name && b.implementation === implementation).map(b => b[field]);
export function validateProcess(measured, identity) {
  assert.deepEqual(measured.settings, settings); assert.equal(measured.blocks.length, 480, 'complete process requires 480 blocks');
  assert.equal(measured.timingSha256, identity, 'resume requires unchanged timing code');
}
function table(processes) {
  const lines = ['| Process / workload | Ring | Web | Floor | Ring minus web |', '|---|---:|---:|---:|---:|'];
  const show = s => `${s.median.toFixed(2)} [${s.q1.toFixed(2)}, ${s.q3.toFixed(2)}]; ${s.least.toFixed(2)}`;
  for (const [label, group] of [...processes.map((p, i) => [`P${i + 1}`, [p]]), ['Overall', processes]]) {
    for (const [name, , draws] of workloads) {
      const stats = impl => statistics(group.flatMap(p => readings(p, name, impl)), group.length * 40);
      const ring = stats('ring'), web = stats('web');
      lines.push(`| ${label} / ${name === 'steady' ? 'steady' : draws.toLocaleString('en-US')} | ${show(ring)} | ${show(web)} | ${draws >= 2000 ? show(stats('floor')) : '—'} | ${(ring.median - web.median).toFixed(2)} |`);
    }
  }
  return lines.join('\n');
}
async function timingIdentity() {
  const hash = createHash('sha256');
  for (const file of ['blocks.mjs', 'blocks-browser.mjs']) hash.update(await readFile(new URL(file, import.meta.url)));
  return hash.digest('hex');
}
async function measureProcess(chromium, choice, origin, index, smoke) {
    console.log(JSON.stringify({ process: index + 1, status: 'launching' }));
    const browser = await chromium.launch({ executablePath: choice.executable, headless: true, args: ['--enable-unsafe-webgpu'] });
    const disconnected = new Promise(resolve => browser.once('disconnected', resolve));
    try {
      const page = await browser.newPage(), errors = [];
      page.on('pageerror', error => errors.push(error.message));
      await page.goto(`${origin}/measure.html`);
      const cdp = await page.context().newCDPSession(page);
      const traceSettings = { categories: 'v8.execute,blink.user_timing', transferMode: 'ReturnAsStream' };
      await cdp.send('Tracing.start', traceSettings);
      const probe = await page.evaluate(async () => (await import('./measurement/blocks-browser.mjs')).deferredProbe());
      const probeEvents = await traceEnd(cdp), probeTimes = addDeferred(probe, probeEvents);
      const checkProbe = times => {
        assert(times.every(b => b.microtaskDurationUs >= 4000), 'deferred CPU omitted from trace');
        assert(times.every(b => b.pollMs >= 1.5), 'poll CPU omitted');
        assert(times.every(b => b.totalUs >= b.submitUs + 100), 'deferred CPU omitted from total');
      };
      checkProbe(probeTimes);
      assert.throws(() => checkProbe(probeTimes.map(b => ({ ...b, microtaskDurationUs: 0, microtaskUs: 0 }))), /deferred CPU/);
      assert.throws(() => checkProbe(probeTimes.map(b => ({ ...b, pollMs: 0 }))), /poll CPU/);
      assert.throws(() => checkProbe(probeTimes.map(b => ({ ...b, totalUs: b.submitUs }))), /deferred CPU/);
      const probeCheck = { process: index + 1, blocks: probeTimes, refused: ['omit-microtask', 'omit-poll', 'omit-deferred-total'] };
      console.log(JSON.stringify({ process: index + 1, status: 'measuring' }));
      await cdp.send('Tracing.start', traceSettings);
      const result = await page.evaluate(async smoke => {
        const { comparison } = await import('./measurement/blocks-browser.mjs');
        return smoke ? comparison({ warmup: 100, blocks: 1, frames: 50 }) : comparison();
      }, smoke);
      const events = [...probeEvents, ...await traceEnd(cdp)];
      if(record)await writeFile('gpu/ring/dist/blocks-trace.json', JSON.stringify(events));
      result.blocks = addDeferred(result.blocks, events);
      assert(result.blocks.every(b => b.microtaskBatches > 0), 'missing asynchronous scope callbacks');
      assert.deepEqual(errors, [], 'page exceptions');
      const rendererPid = events.find(e => e.name === 'gpuring:probe:ring:0:start').pid;
      const measured = { process: index + 1, rendererPid, chromium: browser.version(), timingSha256: await timingIdentity(), probeCheck, ...result };
      // The child result travels over stdout; only --record persists measurement artifacts.
      if(record&&!smoke){
        await writeFile(`${prefix}-process-${index + 1}.json`, JSON.stringify(measured));
        await writeFile(`${prefix}-trace-${index + 1}.json`, JSON.stringify(events));
      }
      console.log(JSON.stringify({ process: index + 1, rendererPid, blocks: result.blocks.length, adapter: result.adapters, status: 'measured' }));
      return measured;
    } finally { await Promise.race([browser.close(), disconnected]); }
}
export async function measureInBrowsers(chromium, choice, origin, smoke = false) {
  const processes = [], probeChecks = [];
  const revision = Bun.spawn(['git', 'rev-parse', 'HEAD'], { stdout: 'pipe', stderr: 'inherit' });
  const harnessRevision = (await new Response(revision.stdout).text()).trim(); assert.equal(await revision.exited, 0);
  const resumeAt = process.argv.indexOf('--resume-measurement');
  const resume = resumeAt < 0 ? 0 : Number(process.argv[resumeAt + 1]);
  assert(Number.isInteger(resume) && resume >= 0 && resume < 3, 'resume count must be 0, 1 or 2');
  for (let index = 0; index < (smoke ? 1 : 3); index++) {
    if (smoke) processes.push(await measureProcess(chromium, choice, origin, index, true));
    else {
      if (index >= resume) {
        const child = Bun.spawn([process.execPath, import.meta.path, origin, choice.executable, String(index), ...(record?['--record']:[])], { stdout: 'pipe', stderr: 'inherit' });
        const output = await new Response(child.stdout).text();
        assert.equal(await child.exited, 0, `browser process ${index + 1} must complete`);
        const lines=output.trim().split('\n');console.log(lines.filter(line=>!line.startsWith('{"result":')).join('\n'));
        const measured=JSON.parse(lines.find(line=>line.startsWith('{"result":'))).result;
        validateProcess(measured, await timingIdentity());processes.push(measured);
      }else{
        const measured = JSON.parse(await readFile(`${prefix}-process-${index + 1}.json`, 'utf8'));
        validateProcess(measured, await timingIdentity());processes.push(measured);
      }
    }
    if (processes.at(-1).probeCheck) probeChecks.push(processes.at(-1).probeCheck);
  }
  assert.equal(new Set(processes.map(p => p.rendererPid)).size, processes.length, 'fresh renderer processes from separate browser launches');
  if (smoke) return { status: 'PASS', processes, probeChecks };
  const { sizes } = await import('../build.mjs'), runtime = await sizes();
  const earlier = await Promise.all(['size-ledger', 'measurement-pass2', 'measurement-pass3', 'measurement-blocks', 'measurement-fix1'].map(async name => JSON.parse(await readFile(`gpu/ring/${name}.json`, 'utf8'))));
  if(!record)sameRuntime(runtime,JSON.parse(await readFile('gpu/ring/measurement-fix2.json','utf8')).sizes);
  const hashes = {};
  for (const [implementation, files] of Object.entries(runtime)) for (const { file } of files) hashes[`${implementation}/${file}`] = createHash('sha256').update(await readFile(`gpu/${implementation}/dist/${file}`)).digest('hex');
  const thresholds = Object.fromEntries(['steady', 'draws2000'].map(name => [name, verdict(processes.map(p => ({ ring: readings(p, name, 'ring'), web: readings(p, name, 'web') })))]));
  thresholds.bytes = { ring: runtime.ring.reduce((sum, f) => sum + f.gzip, 0), web: runtime.web.reduce((sum, f) => sum + f.gzip, 0), bound: 40000 };
  thresholds.bytes.verdict = thresholds.bytes.ring <= 40000 ? 'PASS' : 'MISSED';
  const {compression}=await import('./compression.mjs');thresholds.bytes.compression=await compression();
  const steps = JSON.parse(await readFile('gpu/ring/dist/build-steps.json', 'utf8'));
  assert(steps.every(s => ['rustc', 'cargo'].includes(s[0])), 'ring binding generator step');
  thresholds.bindings = { ring: 0, web: 1, verdict: 'PASS', steps };
  const report = {
    method: '100 warmup frames per workload and implementation; 40 alternating pairs of 50 consecutive submissions. performance.now brackets the complete synchronous submit loop. Replies drain only between blocks; synchronous poll+pending time is added. DevTools RunMicrotasks active wall durations on the page thread between block marks add deferred executor callback time, without timer waits or GPU completion. Trace durations are recorded in microseconds; instant events have zero recorded duration and their counts are retained. Quartiles use linear interpolation at (n-1)*p. Preparation, encoding, reply decoding, verification and scope waiting are excluded. The hand-written floor repeats the ring WebGPU calls and arguments without decoding; its scope callbacks are included. Tracing is enabled equally for all implementations; no per-draw timing wrappers remain.',
    settings, harnessRevision, earlierThresholds: earlier.map(r => r.thresholds), thresholds, sizes: runtime, runtimeSha256: hashes, processes, probeChecks, table: table(processes),
  };
  if(record)await writeFile('gpu/ring/measurement-fix2.json', JSON.stringify(report));
  console.log(report.table);
  console.log(JSON.stringify({ thresholds }));
  return report;
}

if (import.meta.main) {
  const { chromium } = await import('playwright-core');
  const result=await measureProcess(chromium, { executable: process.argv[3] }, process.argv[2], Number(process.argv[4]), false);
  console.log(JSON.stringify({result}));
  process.exit(0);
}
