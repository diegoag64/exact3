import {afterAll, beforeAll, expect, test} from 'bun:test';
import {cpus, tmpdir} from 'node:os';
import {existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {resolve} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {inputPoint, inputTimings, summarize} from './bar-driver.mjs';
import {fixtureReady} from './support/browser.mjs';
import {inputFailures, journeyFailures, operations, pageSize, samples, sizes} from './turn-journey-laws.mjs';
import {installProbes, readCounts} from './turn-journey-probe.mjs';
import './turn-journey-laws.test.mjs';
import './delivery-turn-browser.test.mjs';

const modes = ['release', 'development'];
const bar = Bun.TOML.parse(readFileSync(new URL('../../apps/web-fixture/bar.toml', import.meta.url), 'utf8'));
const profile = bar.profiles.mobile_lab;
const frames = 'new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)))';
let browser, servers, output;

beforeAll(async () => {
  output = mkdtempSync(resolve(tmpdir(), 'exact-turn-journey-'));
  const cargo = Bun.spawn(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test', 'turn-journey', 'journey_publications', '--', '--exact'],
    {env: {...process.env, CARGO_INCREMENTAL: '0', EXACT_JOURNEY_OUTPUT: output},
      stdout: 'inherit', stderr: 'inherit'});
  expect(await cargo.exited).toBe(0);
  servers = Object.fromEntries(modes.map(mode => [mode, Bun.serve({hostname: '127.0.0.1', port: 0, fetch(request) {
    const parts = new URL(request.url).pathname.slice(1).split('/');
    const last = parts.at(-1);
    const name = resolve(output, mode, ...parts, ...(!last || !last.includes('.') ? ['index.html'] : []));
    if (!existsSync(name)) return new Response('', {status: 404});
    return new Response(Bun.file(name), {headers: {'cache-control': 'no-store'}});
  }})]));
  browser = await cdpBrowser({needs: ['perf']});
}, 240000);

afterAll(async () => {
  await browser?.close();
  for (const server of Object.values(servers ?? {})) server.stop(true);
  if (output) rmSync(output, {recursive: true, force: true});
});

async function newPage(mode) {
  const {targetId, sessionId} = await browser.page();
  const {url: address} = servers[mode];
  const url = address.href;
  const call = (method, params = {}) => browser.cdp.send(method, params, sessionId);
  const page = {browser, sessionId, url, call, async evaluate(expression) {
    const response = await call('Runtime.evaluate', {expression, returnByValue: true, awaitPromise: true});
    if (response.exceptionDetails) throw Error(response.exceptionDetails.exception?.description ?? response.exceptionDetails.text);
    return response.result.value;
  }, async load(path = '/') {
    await call('Page.navigate', {url: new URL(path, url).href});
    await fixtureReady(page, 'turn journey ' + path, "document.readyState==='complete' && !!document.querySelector('[data-testid=add]')?.onclick");
    await page.evaluate(frames);
  }};
  const outside = [];
  const listener = message => {
    if (message.sessionId !== sessionId || message.method !== 'Network.requestWillBeSent') return;
    const request = new URL(message.params.request.url);
    if (request.protocol !== 'data:' && request.origin !== address.origin) outside.push(request.href);
  };
  browser.cdp.listeners.push(listener);
  page.close = async () => {
    browser.cdp.listeners.splice(browser.cdp.listeners.indexOf(listener), 1);
    await browser.cdp.send('Target.closeTarget', {targetId});
    expect(outside).toEqual([]);
  };
  await call('Page.enable');
  await call('Network.enable');
  await call('Emulation.setCPUThrottlingRate', {rate: profile.cpu_slowdown});
  await call('Network.emulateNetworkConditions', {
    offline: false, latency: profile.rtt_ms, connectionType: 'cellular3g',
    downloadThroughput: profile.down_kbps * 1000 / 8, uploadThroughput: profile.up_kbps * 1000 / 8,
  });
  const [width, height] = profile.viewport;
  await call('Emulation.setDeviceMetricsOverride', {width, height, deviceScaleFactor: 1, mobile: true});
  await call('Page.addScriptToEvaluateOnNewDocument', {source: `(${captureInputs.toString()})()`});
  return page;
}

function captureInputs() {
  globalThis.journey = {events: [], errors: [], delay: false};
  addEventListener('error', e => journey.errors.push(e.message));
  addEventListener('unhandledrejection', e => journey.errors.push(String(e.reason)));
  for (const type of ['click', 'keydown', 'input']) addEventListener(type, e => {
    if (!e.isTrusted) return;
    journey.events.push({type, at: e.timeStamp, target: e.target.closest('[data-testid]')?.dataset.testid});
    if (type === 'click' && journey.delay) {
      journey.delay = false;
      const deadline = performance.now() + 250;
      while (performance.now() < deadline) { /* delay this input's publication */ }
    }
  }, true);
}

const selector = id => `document.querySelector(${JSON.stringify('[data-testid="' + id + '"]')})`;
async function input(page, target, key, willDispatch) {
  const node = selector(target);
  await page.evaluate(`{
    const node=${node};
    if(!node || node.closest('[inert]') || !node.getClientRects().length) throw Error('Unavailable input: '+${JSON.stringify(target)});
    node.scrollIntoView({block:'center',inline:'nearest'});
    if (${key !== undefined}) {node.focus();node.setSelectionRange(0,node.value.length);}
  }`);
  await page.evaluate(frames);
  const before = await page.evaluate('journey.events.length');
  const point = key === undefined
    ? await page.evaluate(`(${inputPoint.toString()})(${node}.getBoundingClientRect(),visualViewport)`)
    : null;
  await willDispatch();
  if (key === undefined) {
    for (const type of ['mousePressed', 'mouseReleased']) {
      await page.call('Input.dispatchMouseEvent', {type, button: 'left', clickCount: 1, ...point});
    }
  } else {
    const keyInfo = key === 'Backspace' ? {key, code: key, windowsVirtualKeyCode: 8}
      : {key, code: key === 'x' ? 'KeyX' : 'Digit2', windowsVirtualKeyCode: key.toUpperCase().charCodeAt(0)};
    await page.call('Input.dispatchKeyEvent', {
      ...keyInfo, type: key === 'Backspace' ? 'rawKeyDown' : 'keyDown', ...(key === 'Backspace' ? {} : {text: key}),
    });
    await page.call('Input.dispatchKeyEvent', {...keyInfo, type: 'keyUp'});
  }
  const events = await page.evaluate(`journey.events.slice(${before})`);
  const expected = key === undefined ? ['click'] : ['keydown', 'input'];
  expect(events.map(event => [event.type, event.target])).toEqual(expected.map(type => [type, target]));
  return events;
}

function view() {
  const by = id => document.querySelector('[data-testid="' + id + '"]');
  const visible = node => !!node?.getClientRects().length && !node.closest('[inert]');
  return {
    covered: location.pathname.endsWith('/cart') || location.pathname.endsWith('/cart/'),
    catalogue: visible(by('catalogue')), cartPane: visible(by('cart-pane')),
    n: Number(by('retained')?.textContent ?? 0),
    start: Number(by('page-start')?.textContent ?? 0),
    note: by('draft')?.value, noteLength: by('draft-length')?.textContent,
    cart: Number(by('cart-count')?.textContent),
    rows: [...(by('catalogue')?.children ?? [])].map(node => [node.firstElementChild.textContent, node.querySelector('input').value]),
    errors: globalThis.journey?.errors ?? [],
  };
}

function model() {
  return {n: 0, start: 0, note: '', cart: 0, covered: false, quantities: new Map()};
}

async function outcome(page, state) {
  expect(await page.evaluate(`(${view.toString()})()`)).toEqual({
    covered: state.covered, catalogue: !state.covered, cartPane: state.covered,
    n: state.n, start: state.start, note: state.note, noteLength: String(state.note.length), cart: state.cart,
    rows: Array.from({length: Math.min(pageSize, state.n - state.start)}, (_, i) => {
      const id = state.start + i;
      return ['Item ' + id, state.quantities.get(id) ?? '1'];
    }),
    errors: [],
  });
}

async function startTrace() {
  const trace = [];
  let finish;
  const completed = new Promise(done => finish = done);
  const listener = message => {
    if (message.method === 'Tracing.dataCollected') trace.push(...message.params.value);
    if (message.method === 'Tracing.tracingComplete') finish();
  };
  browser.cdp.listeners.push(listener);
  await browser.cdp.send('Tracing.start', {
    categories: 'devtools.timeline,v8,disabled-by-default-devtools.timeline', transferMode: 'ReportEvents',
  });
  let stopped = false;
  return async () => {
    if (!stopped) {
      stopped = true;
      try {
        await browser.cdp.send('Tracing.end');
        await completed;
      } finally {
        browser.cdp.listeners.splice(browser.cdp.listeners.indexOf(listener), 1);
      }
    }
    return trace;
  };
}

function timing(trace, frame, url, inputEvents) {
  const earliest = inputEvents[0].at;
  const type = inputEvents[0].type;
  const inputs = inputTimings(trace, frame, earliest - 1)
    .filter(event => event.type === type && Math.abs(event.timeStamp - earliest) <= 1);
  if (inputs.length !== 1) throw Error('Expected one traced ' + type + ' at ' + earliest + ': ' + JSON.stringify(inputs));
  const [event] = inputs;
  const reported = trace.find(item => item.name === 'EventTiming' && item.ph === 'b' && item.args?.data === event);
  // EventTiming begin is the input timestamp on the trace clock. App
  // FunctionCall slices under this interaction exclude layout and the driver.
  const end = reported.ts + event.duration * 1000;
  const calls = trace.filter(item => item.name === 'FunctionCall' && item.ph === 'X'
    && item.ts >= reported.ts && item.ts < end && item.pid === reported.pid && item.tid === reported.tid
    && item.args?.data?.url === url);
  if (!calls.length) throw Error('No application script time for ' + type + ' at ' + earliest);
  let through = -Infinity, scriptUs = 0;
  for (const call of calls.sort((a, b) => a.ts - b.ts)) {
    const next = call.ts + call.dur;
    scriptUs += Math.max(0, next - Math.max(through, call.ts));
    through = Math.max(through, next);
  }
  return {presentedMs: (end - reported.ts) / 1000, scriptMs: scriptUs / 1000};
}

function update(state, action) {
  if (action === 'shown-type') {state.note = 'x'; return ['draft', 'x'];}
  if (action === 'covered-type') {state.note = ''; return ['draft', 'Backspace'];}
  if (action.endsWith('add')) {state.cart++; return ['add'];}
  if (action === 'tab-away') {state.covered = true; return ['cart'];}
  if (action === 'return') {state.covered = false; return ['home'];}
  if (action === 'quantity') {
    state.quantities.set(state.start, '2');
    return ['quantity-' + state.start, '2'];
  }
  if (action === 'page-previous') {
    state.start -= pageSize;
    return ['previous'];
  }
  if (state.start + pageSize >= state.n) {
    state.start = state.n;
    state.n += pageSize;
  } else {
    state.start += pageSize;
  }
  return ['next'];
}

async function trip(mode, sample, {count = false, seed, just} = {}) {
  const page = await newPage(mode);
  const state = model();
  const rows = [];
  let stop;
  try {
    const probe = count ? await installProbes(page, seed) : (await page.load(), null);
    await outcome(page, state);
    expect(await page.evaluate('!!document.body.turnWork')).toBe(mode === 'development');
    const frame = (await page.call('Page.getFrameTree')).frameTree.frame.id;
    if (!count) stop = await startTrace();
    async function step(action, name = action, record = true) {
      const n = state.n;
      const [target, key] = update(state, action);
      let before;
      const events = await input(page, target, key, async () => {
        if (probe && record) {
          before = await page.evaluate('journeyProbe.begin();document.body.turnWork ?? null');
          await page.call('Profiler.takePreciseCoverage');
        }
        if (seed === 'delay' && name === just) await page.evaluate('journey.delay = true');
      });
      await page.evaluate(frames);
      const row = {action: name, n, mode, sample};
      if (probe && record) {
        row.counts = await readCounts(page, probe);
        const after = await page.evaluate('document.body.turnWork ?? null');
        if (after) {
          const total = work => Object.values(work.derives).reduce((sum, value) => sum + value, 0);
          expect(row.counts.derives).toBe(total(after) - total(before));
          expect(row.counts.bindings).toBe(after.bindings - before.bindings);
          expect(row.counts.turns).toBe(after.turns - before.turns);
        }
      } else if (!count) row.events = events;
      await outcome(page, state);
      if (record) rows.push(row);
    }
    if (just) {
      if (just === 'shown-type' && count) await step('page-next', 'setup', false);
      await step(just === 'page' ? 'page-next' : just, just);
    } else {
      for (const n of sizes) {
        while (state.n < n) await step('page-next', 'page-growth');
        for (const action of ['shown-type', 'shown-add', 'tab-away', 'covered-type', 'covered-add', 'return']) {
          await step(action);
        }
        if (n) await step('quantity');
        await step(n ? 'page-previous' : 'page-next', 'page');
        if (n) await step('page-next', 'page-revisit');
      }
    }
    if (stop) {
      // Chromium may report Event Timing after the presentation callback.
      await Bun.sleep(160);
      const trace = await stop();
      for (const row of rows) {
        Object.assign(row, timing(trace, frame, page.url, row.events));
        delete row.events;
      }
    }
    return rows;
  } finally {
    if (stop) await stop();
    await page.close();
  }
}

test('the fixed journey presents every outcome and records each retained-size reading', async () => {
  const rows = [];
  for (const mode of modes) for (let sample = 0; sample < samples; sample++) {
    const counted = await trip(mode, sample, {count: true});
    const timed = await trip(mode, sample);
    expect(counted.length).toBe(timed.length);
    for (const [index, row] of timed.entries()) {
      const {counts, ...key} = counted[index];
      const {presentedMs, scriptMs, ...timedKey} = row;
      expect(timedKey).toEqual(key);
      rows.push({...row, counts});
    }
  }
  for (const mode of modes) for (const n of sizes) for (const action of operations(n)) {
    expect(rows.filter(row => row.mode === mode && row.n === n && row.action === action)).toHaveLength(samples);
  }
  const result = {date: new Date().toISOString(),
    browser: (await browser.cdp.send('Browser.getVersion')).product,
    machine: `${process.platform} ${process.arch}, ${cpus()[0].model}`, profile, rows};
  if (process.env.EXACT_JOURNEY_RECORD) writeFileSync(process.env.EXACT_JOURNEY_RECORD, JSON.stringify(result, null, 2) + '\n');
  const failures = journeyFailures(rows);
  expect(failures).toEqual([]);
  for (const mode of modes) for (const n of [0, sizes.at(-1)]) {
    const measured = rows.filter(row => row.mode === mode && row.n === n && row.action === 'shown-type');
    console.info('JOURNEY_PRESENTED ' + JSON.stringify({mode, n, ...summarize(measured.map(row => row.presentedMs))}));
  }
}, 480000);

test('cold catalogue and cart show the same initial outcomes after activation', async () => {
  for (const mode of modes) for (const path of ['/', '/cart']) {
    const page = await newPage(mode);
    const state = {...model(), covered: path === '/cart'};
    try {
      await page.call('Emulation.setScriptExecutionDisabled', {value: true});
      await page.call('Page.navigate', {url: new URL(path, page.url).href});
      await fixtureReady(page, 'cold journey', "document.readyState==='complete' && !!document.querySelector('[data-testid=draft]')");
      await outcome(page, state);
      await page.call('Emulation.setScriptExecutionDisabled', {value: false});
      await page.load(path);
      await outcome(page, state);
    } finally {
      await page.close();
    }
  }
}, 30000);

for (const [seed, action, law] of [
  ['row', 'shown-type', 'unrelated rows'],
  ['derive', 'page', 'one evaluation per derive'],
  ['turn', 'page', 'one turn'],
  ['delay', 'shown-add', 'presentation'],
]) {
  test('the Chromium journey refuses only the ' + seed + ' seed', async () => {
    const options = {count: seed !== 'delay', just: action};
    for (const mode of modes) {
      const [base] = await trip(mode, 0, options);
      expect(inputFailures(base)).toEqual([]);
      const [mutated] = await trip(mode, 0, {...options, seed});
      const failures = inputFailures(mutated);
      expect(failures.map(failure => failure.law)).toEqual([law]);
      console.info('JOURNEY_SEED_REFUSED ' + JSON.stringify(failures[0]));
    }
  }, 30000);
}
