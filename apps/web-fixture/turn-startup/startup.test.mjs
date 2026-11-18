import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { brotliCompressSync, constants } from 'node:zlib';
import { parseAst } from 'rolldown/parseAst';
import { cdpBrowser, suiteBrowser } from '../../../tools/browser/launch.mjs';

const root = resolve(import.meta.dir, '../../..');
const ids = size => Array.from({ length: size }, (_, i) => `activation-${i}`);
const rowIds = ids(8);
const sizes = [8, 64];
const awaited = JSON.parse(readFileSync(new URL('./awaited.json', import.meta.url), 'utf8'));
const strict = process.env.EXACT_WEB_STARTUP_STRICT === '1';
const bodyLaws = ['function-body-count', 'executable-body-bytes'];
const taskLaw = 'cold-task-over-50ms';
const pages = new Map();
let browser, temp;

function site(html) {
  const body = brotliCompressSync(html, { params: {
    [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_LGWIN]: 22,
  } });
  return Bun.serve({
    hostname: '127.0.0.1', port: 0,
    fetch(request) {
      if (new URL(request.url).pathname !== '/') return new Response(null, { status: 404 });
      return new Response(body, { headers: { 'content-type': 'text/html; charset=utf-8', 'content-encoding': 'br' } });
    },
  });
}

beforeAll(async () => {
  temp = mkdtempSync(join(tmpdir(), 'exact-turn-startup-'));
  for (const [size, mode] of [[8, 'release'], [64, 'release'], [8, 'development']]) {
    const output = join(temp, `${size}-${mode}`);
    const publisher = join(process.env.CARGO_TARGET_DIR || join(root, 'target'), 'debug', 'exact');
    const args = ['--static-web', 'build', join(import.meta.dir, String(size)), '--out', output];
    if (mode === 'development') args.push('--dev');
    const result = Bun.spawnSync([publisher, ...args], { cwd: root });
    expect(result.exitCode, result.stdout.toString() + result.stderr.toString()).toBe(0);
    pages.set(`/${size}/${mode}/`, readFileSync(join(output, 'index.html'), 'utf8'));
  }
}, 30000);

afterAll(async () => {
  try { await browser?.close(); }
  finally { if (temp) rmSync(temp, { recursive: true, force: true }); }
});

function executableScript(html) {
  const scripts = [...html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/gi)];
  const first = scripts.find(([, attrs]) => !/\btype\s*=\s*["']application\/json["']/i.test(attrs));
  if (!first || first[1].trim() !== '') throw Error('Expected a first inline classic script');
  return first[2];
}

function* syntax(node) {
  if (!node || typeof node !== 'object') return;
  if (typeof node.type === 'string') yield node;
  for (const child of Object.values(node)) {
    if (Array.isArray(child)) {
      for (const entry of child) yield* syntax(entry);
    } else if (child && typeof child === 'object') yield* syntax(child);
  }
}

function measure(source) {
  const tree = parseAst(source);
  const bodies = [...syntax(tree)]
    .filter(node => ['FunctionDeclaration', 'FunctionExpression', 'ArrowFunctionExpression'].includes(node.type))
    .map(({ body }) => body)
    .sort((a, b) => a.start - b.start || b.end - a.end);
  if (bodies.length === 0) throw Error('The release script contains no parsed function bodies');
  // Count the union of the original byte ranges. A nested body is already
  // part of its enclosing executable text, including in an initializer.
  let end = 0, bytes = 0;
  for (const body of bodies) {
    if (body.end <= end) continue;
    bytes += Buffer.byteLength(source.slice(Math.max(end, body.start), body.end));
    end = body.end;
  }
  return { functions: bodies.length, bytes };
}

function bodyFailures(small, large) {
  return [
    ...(small.functions === large.functions ? [] : [bodyLaws[0]]),
    ...(small.bytes === large.bytes ? [] : [bodyLaws[1]]),
  ];
}

function checkAwaited(laws, failures, readings) {
  for (const law of awaited) expect([...bodyLaws, taskLaw]).toContain(law);
  expect(failures, JSON.stringify(readings)).toEqual(strict ? [] : laws.filter(law => awaited.includes(law)));
}

test('release function-body count and executable-body bytes are equal at 8 and 64 rows', () => {
  const readings = sizes.map(size => {
    const source = executableScript(pages.get(`/${size}/release/`));
    return { rows: size, ...measure(source), scriptBytes: Buffer.byteLength(source) };
  });
  console.info('TURN_STARTUP_SOURCE=' + JSON.stringify(readings));
  checkAwaited(bodyLaws, bodyFailures(...readings), readings);
});

test('emitting another copy of the increment action fails both source bounds', () => {
  const source = executableScript(pages.get('/64/release/'));
  // The original turn button stays on the existing lowering when the added
  // row shapes start sharing code. Duplicate its action at that call site.
  const nodes = [...syntax(parseAst(source))];
  const buttons = nodes.filter(node =>
    node.type === 'ObjectExpression' && node.properties.some(property =>
      property.key?.value === 'data-testid' && property.value?.value === 'increment'));
  expect(buttons).toHaveLength(1);
  const objects = nodes.filter(node =>
    node.type === 'ObjectExpression' && node.properties.some(property => property.value?.start === buttons[0].start));
  expect(objects).toHaveLength(1);
  const press = objects[0].properties.find(property => property.key?.name === 'press')?.value;
  const actions = [...syntax(press)].filter(node => node.type === 'CallExpression' && node.callee.name === 'turn');
  expect(actions).toHaveLength(1);
  const [action] = actions[0].arguments;
  expect(action.type).toBe('ArrowFunctionExpression');
  expect([...syntax(action)].filter(node => node.type === 'ArrowFunctionExpression')).toHaveLength(1);

  const original = source.slice(action.start, action.end);
  const replacement = `(${original},${original})`;
  const seed = source.slice(0, action.start) + replacement + source.slice(action.end);
  const control = measure(source), mutated = measure(seed);
  expect(mutated).toEqual({ functions: control.functions + 1, bytes: control.bytes + Buffer.byteLength(original) + 3 });
  expect(bodyFailures(control, control)).toEqual([]);
  expect(bodyFailures(control, mutated)).toEqual(bodyLaws);
  console.info('TURN_STARTUP_SEED=' + JSON.stringify({ control, mutated, failures: bodyFailures(control, mutated) }));
});

async function inPage(size, mode, options, run) {
  browser ??= await suiteBrowser();
  const context = await browser.newContext(options);
  const server = site(pages.get(`/${size}/${mode}/`));
  try {
    const page = await context.newPage(), errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await run(page, server.url.href);
    expect(errors).toEqual([]);
  } finally {
    server.stop(true);
    await context.close();
  }
}

const buttons = page => page.locator('button[data-testid^=activation-]');
const rowCounts = page => buttons(page).allTextContents();
const readIds = page => buttons(page).evaluateAll(nodes => nodes.map(node => node.dataset.testid));

test('release publishes 64 distinct rows before and after activation', async () => {
  for (const javaScriptEnabled of [false, true]) {
    await inPage(64, 'release', { javaScriptEnabled }, async (page, url) => {
      expect((await page.goto(url)).ok()).toBe(true);
      expect(await readIds(page)).toEqual(ids(64));
      expect(await rowCounts(page)).toEqual(ids(64).map(() => '0'));
    });
  }
}, 30000);

for (const mode of ['release', 'development']) {
  test(`${mode} accepts every row's press and preserves all rows after a refused turn`, async () => {
    const wanted = value => rowIds.map(() => String(value));
    await inPage(8, mode, { javaScriptEnabled: false }, async (page, url) => {
      expect((await page.goto(url)).ok()).toBe(true);
      expect(await rowCounts(page)).toEqual(wanted(0));
    });
    await inPage(8, mode, {}, async (page, url) => {
      expect((await page.goto(url)).ok()).toBe(true);
      expect(await rowCounts(page)).toEqual(wanted(0));
      expect(await readIds(page)).toEqual(rowIds);

      for (const [i, id] of rowIds.entries()) {
        await page.getByTestId(id).click();
        expect(await rowCounts(page), id).toEqual(wanted(i + 1));
        if (mode === 'development') expect(await page.evaluate(() => document.body.exact.verdict)).toBe('Accepted');
      }

      await page.getByTestId('refuse').click();
      expect(await rowCounts(page)).toEqual(wanted(8));
      if (mode === 'development') expect(await page.evaluate(() => document.body.exact.verdict)).toBe('CommitRefused');
      await page.getByTestId(rowIds[0]).click();
      expect(await rowCounts(page)).toEqual(wanted(9));
    });
  }, 30000);
}

function observeStartup() {
  const tasks = [], errors = [];
  const collect = entries => tasks.push(...entries.map(({ startTime, duration }) => ({ startTime, duration })));
  const observer = new PerformanceObserver(list => collect(list.getEntries()));
  observer.observe({ type: 'longtask', buffered: true });
  addEventListener('error', event => errors.push(event.message));
  const start = performance.now();
  addEventListener('load', () => {
    const end = performance.now();
    const buttons = [...document.querySelectorAll('button[data-testid^=activation-]')];
    const live = buttons.filter(button => typeof button.onclick === 'function').length;
    // Let paint timing and the observer report the final overlapping task.
    requestAnimationFrame(() => requestAnimationFrame(() => {
      collect(observer.takeRecords());
      observer.disconnect();
      const paint = performance.getEntriesByName('first-paint')[0]?.startTime;
      const finish = Math.max(end, paint);
      window.startupReading = {
        start, paint, end, live, errors, counts: buttons.map(button => button.textContent),
        tasks: tasks.filter(task => task.startTime <= finish && task.startTime + task.duration >= start),
      };
    }));
  }, { once: true });
}

async function coldSample(url) {
  const chrome = await cdpBrowser({ needs: ['perf'] });
  try {
    const { sessionId } = await chrome.page();
    const send = (method, params = {}) => chrome.cdp.send(method, params, sessionId);
    await send('Page.enable');
    await send('Emulation.setCPUThrottlingRate', { rate: 4 });
    await send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
    await send('Network.enable');
    await send('Network.emulateNetworkConditions', {
      offline: false, latency: 150, downloadThroughput: 1600 * 1000 / 8, uploadThroughput: 750 * 1000 / 8,
      connectionType: 'cellular3g',
    });
    await send('Page.addScriptToEvaluateOnNewDocument', { source: `(${observeStartup})()` });
    const navigation = await send('Page.navigate', { url });
    expect(navigation.errorText).toBeUndefined();
    const deadline = Date.now() + 10000;
    while (Date.now() < deadline) {
      const { result, exceptionDetails } = await send('Runtime.evaluate', {
        expression: 'window.startupReading', returnByValue: true,
      });
      if (exceptionDetails) throw Error(JSON.stringify(exceptionDetails));
      if (result.value) return result.value;
      await Bun.sleep(20);
    }
    throw Error('The cold publication did not reach first paint and activation');
  } finally { await chrome.close(); }
}

test('release activation overlaps no task over 50 ms in five cold eight-row loads', async () => {
  const server = site(pages.get('/8/release/')), readings = [];
  try {
    for (let sample = 0; sample < 5; sample++) readings.push(await coldSample(server.url.href));
  } finally { server.stop(true); }
  console.info('TURN_STARTUP_COLD=' + JSON.stringify(readings));
  for (const reading of readings) {
    expect(reading.errors).toEqual([]);
    expect(reading.paint).toBeGreaterThan(reading.start);
    expect(reading.live).toBe(rowIds.length);
    expect(reading.counts).toEqual(rowIds.map(() => '0'));
  }
  const over = readings.flatMap(row => row.tasks).filter(task => task.duration > 50);
  checkAwaited([taskLaw], over.length ? [taskLaw] : [], readings);
}, 60000);
