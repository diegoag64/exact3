import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { brotliCompressSync, constants } from 'node:zlib';
import { parseAst } from 'rolldown/parseAst';
import { cdpBrowser, suiteBrowser } from '../../../tools/browser/launch.mjs';
import { tool } from '../../../tools/browser/paths.mjs';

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

function publish(app,mode,output) {
  const publisher = (process.env.EXACT_TEST_TOOLS === undefined && process.env.EXACT_WEB_STARTUP_PUBLISHER) || tool(root, 'exact', ['-p', 'exact-cli', '--bin', 'exact']);
  const args = ['--static-web', 'build', app, '--out', output];
  if (mode === 'development') args.push('--dev');
  const result = Bun.spawnSync([publisher,...args], {cwd:root});
  expect(result.exitCode, result.stdout.toString()+result.stderr.toString()).toBe(0);
  return readFileSync(join(output,'index.html'),'utf8');
}

beforeAll(async () => {
  temp = mkdtempSync(join(tmpdir(), 'exact-turn-startup-'));
  for (const [size, mode] of sizes.flatMap(size => ['release','development'].map(mode => [size,mode]))) {
    const output = join(temp, `${size}-${mode}`);
    pages.set(`/${size}/${mode}/`, publish(join(import.meta.dir,String(size)),mode,output));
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

function siteRecords(html) {
  const tables = [...html.matchAll(/<script type="application\/json">([\s\S]*?)<\/script>/g)];
  expect(tables).toHaveLength(1);
  const [group] = JSON.parse(tables[0][1]);
  return group;
}

test('both publications keep distinct sites in inert records and share the node functions', () => {
  for (const mode of ['release','development']) {
    const counts = sizes.map(size => {
      const html = pages.get(`/${size}/${mode}/`), group = siteRecords(html);
      expect(group.map(row => row[4])).toEqual(ids(size));
      expect(new Set(group.flatMap(row => row.slice(0,3))).size).toBe(3*size);
      expect(new Set(group.map(row => row[3])).size).toBe(size);
      const nodes = [...syntax(parseAst(executableScript(html)))];
      return nodes.filter(n => n.type === 'FunctionDeclaration' && n.body.body.some(stmt =>
        stmt.type === 'ReturnStatement' && stmt.argument?.type === 'ObjectExpression' &&
        stmt.argument.properties.some(prop => prop.key?.name === 'tag'))).length;
    });
    expect(counts).toEqual([3,3]);
  }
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

async function inPage(size, mode, options, run, html = pages.get(`/${size}/${mode}/`)) {
  browser ??= await suiteBrowser();
  const context = await browser.newContext(options);
  const server = site(html);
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

test('two mounted visits keep separate row identities for the same shared sites', async () => {
  const base = join(import.meta.dir,'8'), app = mkdtempSync(join(temp,'visits-'));
  const lines = readFileSync(join(base,'app.contract'),'utf8').split('\n');
  const home = '            if e.name == "home"';
  expect(lines.filter(line=>line===home)).toHaveLength(1);
  lines[lines.indexOf(home)] += ' or e.name == "collection"';
  writeFileSync(join(app,'app.contract'),lines.join('\n'));
  writeFileSync(join(app,'app.json'),readFileSync(join(base,'app.json')));
  for (const mode of ['release','development']) {
    pages.set(`/visits/${mode}/`,publish(app,mode,join(app,mode)));
    await inPage('visits',mode,{},async(page,url)=>{
      await page.goto(url);
      const visible = page.locator('button[data-testid="activation-0"]:visible');
      const old = await visible.evaluate(node => node.dataset.k);
      await page.getByTestId('open').click();
      await visible.waitFor();
      const keys = await page.getByTestId('activation-0').evaluateAll(nodes=>nodes.map(n=>n.dataset.k));
      expect(keys).toHaveLength(2);
      expect(new Set(keys).size).toBe(2);
      expect(await visible.getAttribute('data-k')).not.toBe(old);
      await visible.click();
      expect(await visible.textContent()).toBe('1');
      await page.getByTestId('refuse').click();
      expect(await visible.textContent()).toBe('1');
      await page.goBack();
      await visible.waitFor();
      expect(await visible.getAttribute('data-k')).toBe(old);
      expect(await visible.textContent()).toBe('1');
    });
  }
},30000);

const independent = join(import.meta.dir, 'independent');
const selectedId = i => i === 2 ? 'independent-2-</script><script>' : `independent-${i}`;
const selectedButtons = page => page.locator('button[data-testid^=independent-]');
const selectedLabels = (first, size = 8) => [first, ...Array(size - 1).fill('Other')];
const independentSource = () => readFileSync(join(independent, 'app.contract'), 'utf8');

function hook(source, anchor, replacement) {
  expect(source.split(anchor), anchor).toHaveLength(2);
  return source.replace(anchor, () => replacement);
}

function variant(name, program, mode) {
  const app = mkdtempSync(join(temp, name + '-'));
  writeFileSync(join(app, 'app.contract'), program);
  writeFileSync(join(app, 'app.json'), readFileSync(join(independent, 'app.json')));
  return publish(app, mode, join(app, 'out'));
}

const shapeCall = 'row.action(e,row.site,row.instance)';
const initial = '  state primary = "First"';
const labelBody = '    primary = range(valid ? 0 : -1).length == 0 ? value : ""';
const doorCheck = "if(this.dataset.k!==row.key||this.disabled||this.closest('[inert]'))return 'Dropped';";

function independentPage(size, mode, changeVersion = false) {
  const extra = Array.from({ length: size - 8 }, (_, i) =>
    `              column\n                button press=label("Site ${i + 8}", true) testId="independent-${i + 8}"\n                  text siblings\n`,
  ).join('');
  let source = independentSource();
  if (changeVersion) {
    source = hook(source, initial, initial + '\n  derive revision = primary + "!"');
    source = hook(source, '                text "Plain"', '                text "Plain"\n              text `${revision}`');
  }
  return variant('independent', source + extra, mode);
}

async function checkBoundary(mode, html) {
  await inPage('boundary', mode, {}, async (page, url) => {
    expect((await page.goto(url)).ok()).toBe(true);
    const button = page.getByTestId(selectedId(0));
    expect(await button.evaluate(node => typeof node.onclick), 'activation').toBe('function');
    await button.click();
    expect(await selectedButtons(page).allTextContents()).toEqual(selectedLabels('const view=()=>'));
  }, html);
}

async function checkMounted(mode, html, cold, condition) {
  await inPage('mounted', mode, {}, async (page, url) => {
    expect((await page.goto(url)).ok()).toBe(true);
    await page.getByTestId(selectedId(0)).click();
    expect(await selectedButtons(page).allTextContents()).toEqual(cold);
    const target = page.getByTestId(selectedId(2));
    await target.evaluate(button => {
      window.savedPress = () => button.onclick(new MouseEvent('click', { bubbles: true }));
    });
    if (!condition || condition === 'stale key') {
      const result = await target.evaluate(button => {
        const key = button.dataset.k;
        button.dataset.k = key + '-stale';
        const result = window.savedPress();
        button.dataset.k = key;
        return result;
      });
      expect(result, 'stale key').toBe('Dropped');
      expect(await selectedButtons(page).allTextContents()).toEqual(cold);
    }
    if (!condition || condition === 'disabled button') {
      const result = await target.evaluate(button => {
        button.disabled = true;
        const result = window.savedPress();
        button.disabled = false;
        return result;
      });
      expect(result, 'disabled button').toBe('Dropped');
      expect(await selectedButtons(page).allTextContents()).toEqual(cold);
    }
    await page.getByTestId('away').click();
    expect(new URL(page.url()).pathname).toBe('/away');
    const covered = await page.getByTestId(selectedId(2)).evaluate(node => [node.isConnected, !!node.closest('[inert]')]);
    expect(covered).toEqual([true, true]);
    await page.evaluate(() => window.savedPress());
    await page.getByTestId('home').click();
    expect(new URL(page.url()).pathname).toBe('/');
    expect(await selectedButtons(page).allTextContents(), 'covered press').toEqual(cold);
    await page.getByTestId(selectedId(2)).click();
    expect(await selectedButtons(page).allTextContents()).toEqual(selectedLabels('</script><script>'));
  }, html);
}

async function changeOne(mode, size, html) {
  await inPage('independent', mode, {}, async (page, url) => {
    expect((await page.goto(url)).ok()).toBe(true);
    expect(await selectedButtons(page).allTextContents()).toEqual(selectedLabels('First', size));
    await page.getByTestId(selectedId(1)).click();
    expect(await selectedButtons(page).allTextContents(), 'refused selected press').toEqual(selectedLabels('First', size));
    if (mode === 'development') expect(await page.evaluate(() => document.body.exact.verdict)).toBe('CommitRefused');
    const changes = await page.getByTestId(selectedId(0)).evaluate(button => {
      const controls = [...document.querySelectorAll('button[data-testid^=independent-]')];
      const texts = controls.map(node => node.firstElementChild.firstChild);
      const observer = new MutationObserver(() => {});
      observer.observe(document.body, { subtree: true, characterData: true, childList: true, attributes: true });
      button.click();
      const records = observer.takeRecords();
      observer.disconnect();
      return {
        mutations: records.map(entry => [entry.type, texts.indexOf(entry.target)]),
        retained: texts.every((text, i) => controls[i].firstElementChild.firstChild === text),
      };
    });
    expect(changes).toEqual({ mutations: [['characterData', 0]], retained: true });
    expect(await selectedButtons(page).allTextContents()).toEqual(selectedLabels('Changed', size));
    if (mode === 'development') {
      expect(await page.evaluate(() => document.body.exact.verdict)).toBe('Accepted');
      expect(await page.evaluate(id => document.body.sessionHost.texts(id), selectedId(0))).toEqual(['Changed']);
    }
    await page.getByTestId(selectedId(2)).click();
    expect(await selectedButtons(page).allTextContents()).toEqual(selectedLabels('</script><script>', size));
  }, html);
}

for (const mode of ['release', 'development']) {
  test(`${mode} treats the view declaration spelling as action data`, async () => {
    const plain = '              button press=label("Plain changed", true) testId="plain"\n                text "Plain"\n';
    const sourceProgram = hook(hook(independentSource(), plain, ''), labelBody, '    primary = "const view=()=>"');
    const html = variant('boundary', sourceProgram, mode);
    expect(siteRecords(html)).toHaveLength(8);
    await checkBoundary(mode, html);
    const source = executableScript(html), marker = '"const view=()=>"';
    const afterMarker = source.indexOf(marker) + marker.length - 1;
    expect(source.split(marker)).toHaveLength(2);
    const seed = source.slice(0, afterMarker) + 'const routeDepth=[];throw Error("seed");' + source.slice(afterMarker);
    await expect(checkBoundary(mode, hook(html, source, seed))).rejects.toThrow('activation');
  }, 30000);

  test(`${mode} shared site data follows the mounted visit and matches a rebuilt snapshot`, async () => {
    const html = variant('mounted', independentSource(), mode);
    const rebuilt = variant('rebuilt', hook(independentSource(), initial, '  state primary = "Changed"'), mode);
    let cold;
    await inPage('rebuilt', mode, { javaScriptEnabled: false }, async (page, url) => {
      expect((await page.goto(url)).ok()).toBe(true);
      cold = await selectedButtons(page).allTextContents();
      expect(cold).toEqual(selectedLabels('Changed'));
    }, rebuilt);
    await checkMounted(mode, html, cold);
    for (const [guard, failure] of [
      ["||this.closest('[inert]')", 'covered press'],
      ['this.dataset.k!==row.key||', 'stale key'],
      ['this.disabled||', 'disabled button'],
    ]) {
      const seeded = hook(html, doorCheck, hook(doorCheck, guard, ''));
      await expect(checkMounted(mode, seeded, cold, failure)).rejects.toThrow(failure);
    }
  }, 30000);

  test(`${mode} dispatches differing literal arguments and patches the exact text node`, async () => {
    const sourceReadings = [];
    for (const size of sizes) {
      const html = independentPage(size, mode);
      sourceReadings.push(measure(executableScript(html)));
      const sites = siteRecords(html);
      expect(sites.map(row => row[4])).toEqual(Array.from({ length: size }, (_, i) => selectedId(i)));
      await changeOne(mode, size, html);
      const seed = hook(html, shapeCall, 'row.action(e,shapeSites[0][0],row.instance)');
      await expect(changeOne(mode, size, seed)).rejects.toThrow('refused selected press');
    }
    if (mode === 'release') {
      console.info('TURN_INDEPENDENT_SOURCE=' + JSON.stringify(sourceReadings));
      expect(bodyFailures(...sourceReadings)).toEqual([]);
    }
  }, 30000);
}

for (const mode of ['release', 'development']) {
  test(`${mode} refuses sharing for an action reading a visit-owned derive`, async () => {
    const source = readFileSync(join(import.meta.dir, 'owned-visit', 'app.contract'), 'utf8');
    const html = variant('owned-visit', source, mode);
    const literal = ['choose-a', 'choose-b'].reduce((program, id) => hook(
      program, `press=select(selection) testId="${id}"`, `press=select("/detail/b!") testId="${id}"`,
    ), source);
    const unowned = variant('unowned-visit', literal, mode);
    expect(siteRecords(unowned).map(row => row[4])).toEqual(['choose-a', 'choose-b']);
    expect(html).not.toContain('<script type="application/json">');
    await inPage('owned-visit', mode, {}, async (page, url) => {
      expect((await page.goto(url)).ok()).toBe(true);
      await page.getByTestId('open-a').click();
      expect(new URL(page.url()).pathname).toBe('/detail/a');
      const keys = page.getByTestId('choose-a');
      const first = await keys.getAttribute('data-k');
      await page.getByTestId('open-b').click();
      expect(new URL(page.url()).pathname).toBe('/detail/b');
      const second = page.locator('button[data-testid="choose-b"]:visible');
      expect(await keys.count()).toBe(2);
      expect(await keys.evaluateAll(nodes => new Set(nodes.map(node => node.dataset.k)).size)).toBe(2);
      expect(await keys.first().getAttribute('data-k')).toBe(first);
      const texts = page.getByTestId('visit-text');
      expect(await texts.allTextContents()).toEqual(['Initial', 'Initial']);
      await second.click();
      expect(await texts.allTextContents()).toEqual(['Initial', 'Chosen']);
      await page.goBack();
      expect(new URL(page.url()).pathname).toBe('/detail/a');
      expect(await texts.allTextContents()).toEqual(['Initial']);
      await page.getByTestId('choose-a').click();
      expect(await texts.allTextContents()).toEqual(['Chosen']);
    }, html);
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
  // A five-load sample can meet an awaited timing bound on a shared machine.
  expect(over.length === 0 || (!strict && awaited.includes(taskLaw)), JSON.stringify(readings)).toBe(true);
}, 60000);

function counted(html, seed) {
  const script = executableScript(html), nodes = [...syntax(parseAst(script))];
  const edits = [];
  function only(matches) {
    expect(matches).toHaveLength(1);
    return matches[0];
  }
  const body = name => only(nodes.filter(n => n.type === 'FunctionDeclaration' && n.id?.name === name)).body;
  const kept = body('kept'), patch = body('patch');
  edits.push([kept.start+1,'globalThis.rowWork && rowWork.visits++;']);
  const loop = only([...syntax(patch)].filter(n => n.type === 'ForOfStatement' && n.right.name === 'rows'));
  edits.push([loop.body.start+1,'globalThis.rowWork && rowWork.patches++;']);
  if (seed) {
    const hit = only([...syntax(kept)].filter(n => n.type === 'IfStatement' &&
      [...syntax(n.consequent)].some(x => x.type === 'ReturnStatement')));
    edits.push([hit.test.start,'false&&']);
  }
  let instrumented = script;
  for (const [at,insert] of edits.sort(([a],[b]) => b-a))
    instrumented = instrumented.slice(0,at) + insert + instrumented.slice(at);
  const start = html.indexOf(script);
  return html.slice(0,start) + instrumented + html.slice(start+script.length);
}

function keptBody(source) {
  const functions = [...syntax(parseAst(source))].filter(
    n => n.type === 'FunctionDeclaration' && n.id.name === 'kept',
  );
  expect(functions).toHaveLength(1);
  return functions[0].body;
}

function callbackCreations(body) {
  return [...syntax(body)].filter(n => n.type === 'ArrowFunctionExpression'
    || (n.type === 'CallExpression' && n.callee.property?.name === 'bind'));
}

function countCacheHits(html, seed) {
  const source = executableScript(html), body = keptBody(source);
  const hits = [...syntax(body)].filter(n => n.type === 'ReturnStatement' && source.slice(n.argument.start, n.argument.end) === 'old.value');
  expect(hits).toHaveLength(1);
  const edits = [
    [body.start + 1, 'const reading=globalThis.cacheReading,start=reading?.created;'],
    [hits[0].argument.start, '(site&&reading&&(reading.hits++,reading.callbacks+=reading.created-start),'],
    [hits[0].argument.end, ')'],
  ];
  for (const node of callbackCreations(body)) {
    edits.push([node.start, '(reading&&reading.created++,'], [node.end, ')']);
  }
  if (seed) edits[0][1] += 'if(site)compute=(reading&&reading.created++,compute.bind(null,site,key,inputs));';
  let instrumented = source;
  for (const [at, text] of edits.sort(([a], [b]) => b - a)) {
    instrumented = instrumented.slice(0, at) + text + instrumented.slice(at);
  }
  return hook(html, '<script>' + source + '</script>', '<script>' + instrumented + '</script>');
}

for (const mode of ['release', 'development']) {
  test(`${mode} retained shape cache hits allocate zero callbacks`, async () => {
    const readings = [];
    for (const selection of ['flat', 'leaf', 'routed']) for (const size of sizes) {
      const routed = selection === 'routed';
      const html = routed ? independentPage(size, mode, true) : slotPage(size, selection === 'leaf', mode, 'First', false, true);
      if (mode === 'release') {
        readings.push({ selection, size, callbacks: callbackCreations(keptBody(executableScript(html))).length });
      }
      for (const seed of mode === 'development' ? [false, true] : [false]) {
        await inPage('cache', mode, {}, async (page, url) => {
          expect((await page.goto(url)).ok()).toBe(true);
          const reading = await page.getByTestId(routed ? selectedId(0) : 'south').evaluate((button, dev) => {
            if (dev) globalThis.cacheReading = { hits: 0, created: 0, callbacks: 0 };
            const start = performance.now();
            button.click();
            return { ...globalThis.cacheReading, ms: performance.now() - start };
          }, mode === 'development');
          expect(await page.getByTestId(routed ? selectedId(0) : 'north').textContent()).toBe(routed ? 'Changed' : 'South');
          if (mode === 'development') readings.push({ selection, size, seed, ...reading });
        }, mode === 'development' ? countCacheHits(html, seed) : html);
      }
    }
    console.info('TURN_SHAPE_CACHE=' + JSON.stringify(readings));
    const failures = readings.filter(reading => reading.callbacks > 0);
    expect(failures, 'callbacks created on retained hits').toEqual(readings.filter(reading => reading.seed));
    if (mode === 'development') {
      for (const { hits, callbacks, seed } of readings) {
        expect(hits).toBeGreaterThan(0);
        expect(callbacks).toBe(seed ? hits : 0);
      }
    }
  }, 30000);
}

function slotPage(size, leaf, mode, title, oneSlot = false, changeVersion = false) {
  const base = join(import.meta.dir,'slots');
  const lines = readFileSync(join(base,'app.contract'),'utf8').trimEnd().split('\n');
  if (oneSlot) {
    expect(lines.at(-1)).toBe('          text label');
    lines[lines.length-1] = '          text title';
  }
  if (!leaf) {
    const loop = '      for item in [1] key=item';
    expect(lines.filter(line => line === loop)).toHaveLength(1);
    lines.splice(lines.indexOf(loop),3);
  }
  for (let row = 2; row < size; row++)
    lines.push('      column', `        button press=choose("Site ${row}") testId="slot-${row}"`, oneSlot ? '          text title' : '          text label');
  const app = mkdtempSync(join(temp,'slots-'));
  const initial = '  state title = "First"';
  expect(lines.filter(line => line === initial)).toHaveLength(1);
  const init = lines.indexOf(initial);
  lines[init] = '  state title = '+JSON.stringify(title);
  let program = lines.join('\n') + '\n';
  if (changeVersion) program = hook(program, '    title = value\n', '    title = value\n    version = version + 1\n');
  writeFileSync(join(app,'app.contract'),program);
  writeFileSync(join(app,'app.json'),readFileSync(join(base,'app.json')));
  return publish(app,mode,join(app,'out'));
}

test('a site can read another compatible declared slot without adding executable source', () => {
  const small = slotPage(8,true,'release','First',true);
  const large = slotPage(64,true,'release','First');
  expect(new Set(siteRecords(small).map(row=>row[5])).size).toBe(1);
  expect(new Set(siteRecords(large).map(row=>row[5])).size).toBe(2);
  expect(measure(executableScript(large))).toEqual(measure(executableScript(small)));
});

for (const mode of ['release','development']) {
  test(`${mode} changes one explicit slot reader at the retained work bound`, async () => {
    for (const leaf of [false,true]) for (const size of sizes) {
      const html = slotPage(size,leaf,mode,'First'), rebuilt = slotPage(size,leaf,mode,'South');
      const read = page => page.locator('button').evaluateAll(nodes => nodes.map(n=>[n.dataset.testid,n.textContent]));
      pages.set('/slots/cold/',rebuilt);
      let cold;
      await inPage('slots','cold',{javaScriptEnabled:false},async(page,url)=>{
        await page.goto(url);
        cold=await read(page);
      });
      expect(cold.length).toBe(size);
      expect(siteRecords(html).map(row=>row[4])).toEqual(cold.map(([id])=>id));
      for (const seed of [false,true]) {
        pages.set('/slots/work/',counted(html,seed));
        await inPage('slots','work',{},async(page,url)=>{
          await page.goto(url);
          const old = await read(page);
          const work = await page.evaluate(()=>{
            const observer=new MutationObserver(()=>{});
            observer.observe(document.body,{subtree:true,characterData:true,childList:true,attributes:true});
            globalThis.rowWork={visits:0,patches:0};
            const start=performance.now();
            document.querySelector('[data-testid=south]').click();
            const ms=performance.now()-start, writes=observer.takeRecords().length;
            observer.disconnect();
            return {...rowWork,writes,ms};
          });
          const live = await read(page);
          expect(live).toEqual(cold);
          expect(live[0]).toEqual(['north','South']);
          expect(old[0]).toEqual(['north','First']);
          expect(live.slice(1)).toEqual(old.slice(1));
          if (!seed) {
            if (mode === 'development') {
              const named = await page.evaluate(() => ['north','south'].map(id => document.body.sessionHost.texts(id)));
              expect(named).toEqual([['South'],['Other']]);
            }
            // A retained reference cannot deliver a press after its node leaves the mount.
            await page.evaluate(()=> {
              const north = document.querySelector('[data-testid=north]'), parent = north.parentNode;
              north.remove();
              north.click();
              parent.append(north);
            });
            expect(await read(page)).toEqual(live);
            await page.getByTestId('north').click();
            expect((await read(page))[0]).toEqual(['north','North']);
          }
          const bound = leaf ? {visits:5, patches:3, writes:2} : {visits:size+6, patches:size+5, writes:1};
          const excess = Object.keys(bound).filter(op => work[op] > bound[op]);
          expect(excess, JSON.stringify(work)).toEqual(seed ? ['visits','patches'] : []);
          console.info('TURN_SHAPE_WORK='+JSON.stringify({mode,size,leaf,seed,...work}));
        });
      }
    }
  },60000);
}
