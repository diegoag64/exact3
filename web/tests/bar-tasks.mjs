import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { chromium as playwright } from 'playwright-core';
import { chromium } from '../../tools/browser/launch.mjs';
import { servePublication, traceTimes } from './bar-driver.mjs';

const barPath = resolve(import.meta.dir, '../../apps/web-fixture/bar.toml');
const limit = 50;
const phases = [
  [/^(v8\.parse|V8\.Parse|ParseHTML|ParseAuthorStyleSheet)/, 'parse'],
  [/^(v8\.compile|V8\.Compile)/, 'compile'],
  [/^(EvaluateScript|EvaluateModule|FunctionCall|v8\.callFunction)$/, 'evaluation'],
  [/^(UpdateLayoutTree|RecalculateStyles|ScheduleStyleRecalculation)$/, 'style'],
  [/^(Layout|InvalidateLayout)$/, 'layout'],
  [/^(PrePaint|Paint|Layerize|Commit)$/, 'paint'],
];

function phaseTimes(children, start, end) {
  const relevant = children.filter(e => e.ph === 'X' && e.dur > 0 && e.ts < end && e.ts + e.dur > start)
    .flatMap(e => {
      const phase = phases.find(([name]) => name.test(e.name))?.[1];
      return phase ? [{ phase, start: Math.max(e.ts, start), end: Math.min(e.ts + e.dur, end), duration: e.dur }] : [];
    }).sort((a,b) => a.duration - b.duration);
  const breaks = [...new Set([start, end, ...relevant.flatMap(item => [item.start, item.end])])].sort((a,b) => a-b);
  const totals = {};
  for (let i=1; i<breaks.length; i++) {
    const slice = relevant.find(item => item.start <= breaks[i-1] && item.end >= breaks[i]);
    const phase = slice?.phase ?? 'other';
    totals[phase] = (totals[phase] ?? 0) + breaks[i] - breaks[i-1];
  }
  return Object.fromEntries(Object.entries(totals).map(([phase, micros]) => [phase, micros / 1000]));
}

export function coldTasks(trace, bounds) {
  const renderer = trace.filter(e => e.pid === bounds.pid && e.tid === bounds.tid);
  return renderer.filter(e => e.name === 'RunTask' && e.ph === 'X' && e.dur > limit * 1000 &&
    e.ts <= bounds.end && e.ts + e.dur > bounds.start)
    .sort((a,b) => a.ts - b.ts)
    .map(e => ({ start_ms: (e.ts - bounds.start) / 1000, duration_ms: e.dur / 1000,
      phases_ms: phaseTimes(renderer, e.ts, e.ts + e.dur) }));
}

export function taskFailures(label, readings) {
  return readings.flatMap((row, i) => row.tasks.map(task =>
    `cold-task/${label} sample ${i+1}: ${task.duration_ms} ms > ${limit} ms (${Object.keys(task.phases_ms).join(', ')})`));
}

function lifecycle(trace, frame, url) {
  const matches = e => (e.args?.data?.frame ?? e.args?.frame) === frame;
  const commit = trace.find(e => e.name === 'CommitLoad' && e.args?.data?.url === url && matches(e));
  if (!commit) throw Error('missing publication document commit');
  const renderer = trace.filter(e => e.pid === commit.pid && e.tid === commit.tid && e.ts >= commit.ts);
  const paint = renderer.find(e => e.name === 'firstPaint' && matches(e));
  const content = renderer.find(e => e.name === 'firstContentfulPaint' && matches(e));
  const parsed = renderer.find(e => e.name === 'MarkDOMContent' && matches(e));
  if (!paint || !content || !parsed) throw Error('missing document paint or parser boundary');
  const evaluates = renderer.filter(e => /^(EvaluateScript|EvaluateModule)$/.test(e.name) &&
    e.args?.data?.url === url && e.ph === 'X' && e.ts <= parsed.ts);
  const scriptEnd = Math.max(commit.ts, ...evaluates.map(e => e.ts + e.dur));
  const render = renderer.find(e => e.name === 'Paint' && matches(e) && e.ts >= scriptEnd);
  const end = Math.max(paint.ts, parsed.ts, scriptEnd, render ? render.ts + render.dur : 0);
  const fromCommit = ts => (ts - commit.ts) / 1000;
  return {
    start: commit.ts, end, pid: commit.pid, tid: commit.tid,
    first_paint_ms: fromCommit(paint.ts), first_contentful_ms: fromCommit(content.ts),
    activation_end_ms: fromCommit(end), evaluations: evaluates.length, renderer,
  };
}

function observer(seed) {
  globalThis.barObservedTasks = [];
  new PerformanceObserver(list => {
    for (const entry of list.getEntries()) globalThis.barObservedTasks.push([entry.startTime, entry.duration]);
  }).observe({ type: 'longtask', buffered: true });
  if (seed) addEventListener('DOMContentLoaded', () => {
    const stop = performance.now() + 66;
    while (performance.now() < stop) {}
  }, { once: true });
}

async function visit(browser, profile, dir, url, requests, ready, seed) {
  const context = await playwright.launchPersistentContext(dir, {
    executablePath: browser.executable, headless: true, chromiumSandbox: process.env.CHROME_NO_SANDBOX !== '1',
    viewport: { width: profile.viewport[0], height: profile.viewport[1] }, isMobile: true,
    serviceWorkers: 'block',
  });
  const page = context.pages()[0];
  const cdp = await context.newCDPSession(page);
  let tracing = false;
  const trace = [];
  const send = (method, params = {}) => cdp.send(method, params);
  const stop = async () => {
    const ready = new Promise(resolve => cdp.once('Tracing.tracingComplete', resolve));
    await send('Tracing.end'); await ready;
    tracing = false;
  };
  try {
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    cdp.on('Tracing.dataCollected', ({ value }) => trace.push(...value));
    await send('Network.enable');
    await send('Emulation.setCPUThrottlingRate', { rate: profile.cpu_slowdown });
    await send('Network.emulateNetworkConditions', { offline: false, latency: profile.rtt_ms,
      downloadThroughput: profile.down_kbps * 1000 / 8, uploadThroughput: profile.up_kbps * 1000 / 8,
      connectionType: 'cellular3g' });
    await page.addInitScript(observer, seed);
    await send('Tracing.start', { categories: 'loading,devtools.timeline,v8,disabled-by-default-devtools.timeline',
      transferMode: 'ReportEvents' });
    tracing = true;
    const before = requests();
    const response = await page.goto(url, { waitUntil: 'load' });
    if (response.status() !== 200 && response.status() !== 404) throw Error(`publication HTTP ${response.status()}`);
    if (!await page.getByTestId(ready).isVisible()) throw Error(`missing visible ${ready}`);
    const observed = await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => {
      const navigation = performance.getEntriesByType('navigation')[0];
      resolve({ tasks: globalThis.barObservedTasks, transfer: navigation.transferSize, encoded: navigation.encodedBodySize,
        paints: performance.getEntriesByType('paint').map(e => e.toJSON()) });
    }))));
    const { frameTree } = await send('Page.getFrameTree');
    await stop();
    if (errors.length) throw Error(errors.join('\n'));
    const { renderer, ...bounds } = lifecycle(trace, frameTree.frame.id, url);
    const tasks = coldTasks(renderer, bounds);
    return { ...Object.fromEntries(Object.entries(bounds).filter(([k]) => k.endsWith('_ms') || k === 'evaluations')),
      ...traceTimes(renderer), tasks, observer: observed.tasks,
      cache: { network_requests: requests() - before, transfer: observed.transfer, encoded: observed.encoded } };
  } finally {
    if (tracing) await stop();
    await context.close();
  }
}

async function run(site, output, publication, only, seed, samples) {
  const bar = Bun.TOML.parse(readFileSync(barPath, 'utf8'));
  const browser = chromium({ needs: ['perf'] });
  if (browser.unavailable) throw Error(browser.unavailable);
  const { server, requests } = servePublication(site);
  const readings = [], failures = [], findings = [];
  try {
    for (const route of bar.route) {
      if (only && route.name !== only) continue;
      const row = { route: route.name, publication, cold: [], restart: [] };
      readings.push(row);
      const url = new URL(route.entry_url, server.url).href;
      const requestCount = () => requests.filter(path => path === route.entry_url).length;
      for (let index=0; index<samples; index++) {
        const dir = mkdtempSync(join(tmpdir(), 'exact-bar-restart-'));
        try {
          const cold = await visit(browser, bar.profiles.mobile_lab, dir, url, requestCount, route.ready, seed);
          row.cold.push(cold);
          const repeat = await visit(browser, bar.profiles.mobile_lab, dir, url, requestCount, route.ready, seed);
          row.restart.push(repeat);
          if (cold.cache.network_requests !== 1 || cold.cache.transfer <= 0) {
            failures.push(`cold-task/${publication}/${route.name}/cold/${index+1}: missing cold HTTP transfer`);
          }
          if (repeat.cache.network_requests !== 0 || repeat.cache.transfer !== 0) {
            failures.push(`cold-task/${publication}/${route.name}/restart/${index+1}: did not restart from HTTP cache`);
          }
        } catch (error) {
          failures.push(`cold-task/${publication}/${route.name}/${index+1}: ${error.message}`);
        } finally { rmSync(dir, { recursive: true, force: true }); }
      }
      for (const visit of ['cold', 'restart']) {
        if (row[visit].length !== samples) failures.push(`cold-task/${publication}/${route.name}/${visit}: expected ${samples} visits`);
        findings.push(...taskFailures(`${publication}/${route.name}/${visit}`, row[visit]));
      }
      console.info(JSON.stringify({
        route: route.name, publication, cold: row.cold.map(v => v.tasks), restart: row.restart.map(v => v.tasks), failures,
      }));
      writeFileSync(output, JSON.stringify({ readings, failures, findings }, null, 2));
    }
    if (!readings.length) failures.push(`cold-task: unknown route ${only}`);
    for (const issue of [...failures, ...findings]) console.info(issue);
    return [...failures, ...findings];
  } finally { server.stop(true); }
}

async function runRoutes(site, output, publication) {
  const bar = Bun.TOML.parse(readFileSync(barPath, 'utf8'));
  const directory = mkdtempSync(join(tmpdir(), 'exact-bar-task-receipts-'));
  const result = { readings: [], failures: [], findings: [] };
  try {
    // Starting a new Chrome for every visit opens new DevTools pipes. Bound
    // each Bun process to one route's ten Chrome launches.
    for (const route of bar.route) {
      const path = join(directory, route.name + '.json');
      const child = Bun.spawn([process.execPath, import.meta.path, site, path, publication, route.name],
        { stdout: 'inherit', stderr: 'inherit' });
      const code = await child.exited;
      if (!await Bun.file(path).exists()) {
        result.failures.push(`cold-task/${publication}/${route.name}: no receipt (exit ${code})`);
        continue;
      }
      const row = await Bun.file(path).json();
      for (const key of Object.keys(result)) result[key].push(...row[key]);
      if (code !== 0 && !row.findings.length && !row.failures.length)
        result.failures.push(`cold-task/${publication}/${route.name}: exit ${code} after writing its receipt`);
    }
  } finally { rmSync(directory, { recursive: true, force: true }); }
  writeFileSync(output, JSON.stringify(result, null, 2));
  return [...result.failures, ...result.findings];
}

if (import.meta.main) {
  const [site, output, publication = 'release', only, flag] = process.argv.slice(2);
  if (!site || !output) throw Error('Pass the publication directory and output JSON path');
  const seed = flag === '--seed';
  const failures = only ? await run(site, output, publication, only, seed, seed ? 1 : 5)
    : await runRoutes(site, output, publication);
  process.exitCode = failures.length ? 1 : 0;
}
