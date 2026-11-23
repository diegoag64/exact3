import assert from 'node:assert/strict';
import { cpus, release, platform } from 'node:os';
import { readFileSync } from 'node:fs';
import { chromium as playwright } from 'playwright-core';
import { chromium, chromiumSandboxArgs } from '../../tools/browser/launch.mjs';
import { calls, oracle } from './oracle.mjs';
import { origin, trialRoute } from './origin.mjs';

const rounds = Number(process.env.WORKER_CARRIER_ROUNDS ?? 11);
const repeats = Number(process.env.WORKER_CARRIER_REPEATS ?? 40);
const longCount = Number(process.env.WORKER_CARRIER_WORK ?? 30000000);
assert.ok(Number.isInteger(rounds) && rounds >= 1);
assert.ok(Number.isInteger(repeats) && repeats >= 1);
const expected = oracle().values;
const host = await origin();
const chrome = chromium({ needs: ['perf', 'bfcache'] });
if (chrome.unavailable) throw Error(chrome.unavailable);
const browser = await playwright.launch({
  executablePath: chrome.executable, headless: true, args: chromiumSandboxArgs(),
  ignoreDefaultArgs: ['--disable-back-forward-cache'],
});
const bar = Bun.TOML.parse(readFileSync(new URL('../../apps/web-fixture/bar.toml', import.meta.url), 'utf8'));
const profiles = {
  unthrottled: { cpu_slowdown: 1, viewport: [1280, 900] }, mobile_lab: bar.profiles.mobile_lab,
};
const browserErrors = [];
const findings = [];
async function pageFor(profile) {
  const [width, height] = profile.viewport;
  const context = await browser.newContext({
    viewport: { width, height }, isMobile: !!profile.rtt_ms, deviceScaleFactor: 1,
  });
  const page = await context.newPage();
  page.on('pageerror', error => browserErrors.push(error.message));
  const cdp = await context.newCDPSession(page);
  await cdp.send('Network.enable');
  await cdp.send('Emulation.setCPUThrottlingRate', { rate: profile.cpu_slowdown });
  if (profile.rtt_ms) {
    await cdp.send('Network.emulateNetworkConditions', {
      offline: false, latency: profile.rtt_ms, downloadThroughput: profile.down_kbps * 1000 / 8,
      uploadThroughput: profile.up_kbps * 1000 / 8, connectionType: 'cellular3g',
    });
  }
  return { context, page, cdp };
}

function correctness(sample, name) {
  assert.deepEqual(sample.value, expected[name], name + ' differs from native Caltrain');
  const { value, ...metrics } = sample;
  return metrics;
}

async function navigate(page, route) {
  const response = await page.goto(host.address + route);
  assert.equal(response.status(), 200);
  await page.waitForFunction(() => !!window.trial);
}

function cache(readings, route, warm) {
  const { paths } = host.rows[route];
  for (const file of Object.values(paths)) {
    const requests = readings.filter(entry => entry.file === file);
    assert.equal(requests.length, 1, 'exactly one resource sample for ' + file);
    const reading = requests[0];
    const payload = host.files.get(file).compressed.length;
    assert.equal(reading.body, payload, 'Brotli body bytes for ' + file);
    assert.equal(reading.transfer === 0, warm, (warm ? 'cache hit for ' : 'network transfer for ') + file);
  }
}

async function timing(profile, route, mode) {
  const { context, page } = await pageFor(profile);
  try {
    const readings = [];
    for (const warm of [false, true]) {
      await navigate(page, route);
      const start = await page.evaluate(mode => trial.start(mode), mode);
      const reading = correctness(start, 'north');
      reading.navigationToAnswer = start.end;
      reading.resources = await page.evaluate(() => trial.resourceBytes());
      cache(reading.resources, route, warm);
      readings.push(reading);
    }
    const callsTimed = await page.evaluate(async ({ requests, repeats }) => {
      const metrics = {};
      for (const name of Object.keys(requests)) metrics[name] = [];
      for (let i = 0; i < repeats; i++) {
        for (const [name, request] of Object.entries(requests)) metrics[name].push(await trial.call(request));
      }
      return metrics;
    }, { requests: { north: calls.north, station: calls.station, typed: calls.typed, late: calls.late }, repeats });
    for (const [name, samples] of Object.entries(callsTimed)) {
      callsTimed[name] = samples.map(sample => correctness(sample, name));
    }
    return { cold: readings[0], warm: readings[1], calls: callsTimed };
  } finally {
    await context.close();
  }
}

async function variants() {
  const checks = {};
  for (const name of ['full', 'size', 'home']) {
    const { context, page } = await pageFor(profiles.unthrottled);
    try {
      await navigate(page, trialRoute(name, 'worker'));
      const first = process.env.WORKER_CARRIER_SEED === 'wrong-answer' ? calls.south : calls.north;
      correctness(await page.evaluate(request => trial.start('worker', request), first), 'north');
      // Same instance, reversed order, then another pass through retained state.
      const replies = await page.evaluate(async requests => {
        const results = [];
        for (const name of [...Object.keys(requests).reverse(), ...Object.keys(requests)]) {
          results.push([name, await trial.call(requests[name])]);
        }
        return results;
      }, calls);
      for (const [call, reply] of replies) correctness(reply, call);
      assert.equal(replies.length, 2 * Object.keys(calls).length);
      checks[name] = replies.length + 1;
    } finally {
      await context.close();
    }
  }
  return checks;
}

function burned(count) {
  let value = 0;
  for (let i = 0; i < count; i++) value = (Math.imul(value, 31) + i) | 0;
  return value >>> 0;
}
const expectedBurn = burned(longCount);

async function competingInput(profile, mode) {
  const { context, page, cdp } = await pageFor(profile);
  const route = trialRoute('probes', mode);
  try {
    await navigate(page, route);
    correctness(await page.evaluate(mode => trial.start(mode), mode), 'north');
    await page.locator('input').focus();
    await page.locator('input').evaluate(input => { input.value = 'sa'; });
    if (mode === 'worker') {
      await page.evaluate(async count => {
        window.long = await trial.finite(count);
        await window.long.began;
      }, longCount);
      await Bun.sleep(15);
    } else {
      await page.evaluate(count => {
        window.long = new Promise(resolve => setTimeout(() => resolve(trial.finite(count)), 10));
      }, longCount);
      await Bun.sleep(25);
    }
    const key = { key: 'n', code: 'KeyN', windowsVirtualKeyCode: 78, timestamp: Date.now() / 1000 };
    await cdp.send('Input.dispatchKeyEvent', { type: 'keyDown', text: 'n', ...key });
    await cdp.send('Input.dispatchKeyEvent', { type: 'keyUp', ...key });
    const samples = await page.evaluate(async () => {
      const long = await window.long;
      const began = await long.began;
      return { began, origin: performance.timeOrigin, long: await long.done, typed: await trial.search() };
    });
    const board = correctness(samples.long, 'north');
    const search = correctness(samples.typed, 'typed');
    assert.equal(board.work, expectedBurn, 'finite call must finish all its work');
    assert.equal(search.trusted, true);
    assert.equal(search.shown, expected.typed.map(row => row[1]).join(', '));
    assert.equal(await page.locator('#result').textContent(), search.shown);
    const driverKey = key.timestamp * 1000 - samples.origin;
    const driverToFrame = search.key + search.keyToFrame - driverKey;
    const offset = driverKey - samples.began;
    return { search, board, driverToFrame, offset,
      overlap: offset >= 5 && offset <= 30 && driverKey < board.finished,
      longCompute: board.finished - samples.began };
  } finally {
    await context.close();
  }
}

async function faults(profile) {
  const { context, page } = await pageFor(profile);
  const route = trialRoute('probes', 'worker');
  try {
    await navigate(page, route);
    correctness(await page.evaluate(() => trial.start('worker')), 'north');
    const growth = await page.evaluate(() => trial.grow()).then(value => value.growth);
    assert.ok(growth.before >= 17 * 65536 && growth.before <= 1024 * 65536);
    assert.deepEqual(growth, { before: growth.before, wasm: -1, js: 'RangeError', after: growth.before });
    correctness(await page.evaluate(() => trial.call(trial.seedTick())), 'tick');
    await page.evaluate(() => { trial.echoInput(); });
    await page.locator('input').focus();
    const watchdog = await page.evaluate(async () => {
      window.spin = await trial.hung();
      return { at: spin.watchdogAt, before: spin.before, old: spin.old };
    });
    await page.keyboard.press('s');
    const echo = await page.evaluate(() => window.echoFrame);
    const settled = await page.evaluate(() => spin.settle());
    assert.equal(echo.value, 's');
    assert.equal(await page.locator('#echo').textContent(), 's');
    assert.equal(watchdog.before, 2);
    assert.equal(settled.after, 0);
    assert.deepEqual(settled.outcomes, Array(2).fill(['rejected', 'watchdog expired']));
    assert.equal(settled.generation, watchdog.old + 1);
    assert.ok(echo.at >= watchdog.at && echo.at + echo.elapsed < settled.retiredAt,
      'input must be shown while looping Wasm is still running');
    const replacement = correctness(settled.replacement, 'north');
    const files = await page.evaluate(() => trial.resourceBytes());
    for (const file of [host.rows[route].paths.worker, host.rows[route].paths.wasm]) {
      assert.deepEqual(files.filter(entry => entry.file === file).map(entry => entry.transfer === 0),
        [false, true], 'replacement must load same file from cache');
    }
    const trapped = await page.evaluate(() => trial.trap());
    assert.equal(trapped.length, 2);
    assert.ok(trapped.every(([status, why]) => status === 'rejected' && /RuntimeError: unreachable/.test(why)));
    correctness(await page.evaluate(() => trial.start('worker')), 'north');
    await assert.rejects(page.evaluate(() => trial.oom()), /RuntimeError: unreachable/);
    return { growth, echo: echo.elapsed, watchdog: settled.retiredAt - watchdog.at, replacement,
      ended: settled.outcomes.length, relativeTransfer: [false, true], trap: 'RuntimeError: unreachable', trapEnded: trapped.length, oom: 'RuntimeError: unreachable' };
  } finally {
    await context.close();
  }
}

async function loadingRefusals() {
  const route = trialRoute('home', 'worker');
  const paths = host.rows[route].paths;
  const tests = [
    ['worker hash', paths.worker, { status: 200, contentType: 'text/javascript', body: 'throw "tampered";' }, 'Failed to fetch'],
    ['wasm hash', paths.wasm, { status: 200, contentType: 'application/wasm', body: 'different' }, 'Failed to fetch'],
    ['media', paths.wasm, { status: 200, contentType: 'text/plain', body: host.files.get(paths.wasm).bytes }, 'Wrong media type'],
    ['old missing', paths.wasm, { status: 404 }, 'Failed to fetch'],
  ];
  const result = [];
  for (const [name, path, fault, reason] of tests) {
    console.error('loading refusal: ' + name);
    const { context, page } = await pageFor(profiles.unthrottled);
    try {
      await page.route('**' + path, route => route.fulfill(fault));
      await navigate(page, route);
      await assert.rejects(page.evaluate(() => trial.start('worker')), new RegExp(reason));
      await page.unroute('**' + path);
      correctness(await page.evaluate(() => trial.start('worker')), 'north');
      result.push(name + ' refused; same content retry answered');
    } finally {
      await context.close();
    }
  }
  for (const fault of ['signature', 'generation', 'policy']) {
    console.error('loading refusal: ' + fault);
    const { context, page } = await pageFor(profiles.unthrottled);
    try {
      if (fault === 'signature') {
        const manifest = JSON.parse(new TextDecoder().decode(host.files.get(paths.manifest).bytes));
        manifest.signature = Buffer.alloc(64).toString('base64');
        await page.route('**' + paths.manifest, route => route.fulfill({ json: manifest }));
      }
      if (fault === 'generation') {
        const nextManifest = host.rows[trialRoute('next', 'worker')].paths.manifest;
        await page.route('**' + paths.manifest, route => route.fulfill({
          body: Buffer.from(host.files.get(nextManifest).bytes), contentType: 'application/json',
        }));
      }
      if (fault === 'policy') {
        // Let the platform refuse worker startup before the real Wasm fetch ends.
        await page.route('**' + paths.wasm, async route => {
          await Bun.sleep(200);
          await route.continue();
        });
      }
      await navigate(page, fault === 'policy' ? route + '/blocked' : route);
      const message = {
        policy: /[Ff]ailed to construct|[Cc]ontent [Ss]ecurity|[Ww]orker start/,
        signature: /Manifest signature refused/,
        generation: /Manifest generation, interface or graph differs/,
      }[fault];
      await assert.rejects(page.evaluate(() => trial.start('worker')), message);
      result.push(fault + ' refused');
    } finally {
      await context.close();
    }
  }
  return result;
}

async function deploy() {
  const { context, page } = await pageFor(profiles.unthrottled);
  const old = trialRoute('home', 'worker');
  const next = trialRoute('next', 'worker');
  const oldFile = host.rows[old].paths.wasm;
  const nextFile = host.rows[next].paths.wasm;
  const loads = [];
  let missing = false;
  try {
    await page.route('**/*.wasm', route => {
      const path = new URL(route.request().url()).pathname;
      loads.push(path);
      return missing && path === oldFile ? route.fulfill({ status: 404 }) : route.continue();
    });
    await navigate(page, old);
    correctness(await page.evaluate(() => trial.start('worker')), 'north');
    await page.evaluate(() => {
      history.pushState({}, '', '/retained-location');
      trial.retire('replacement');
    });
    const newer = await context.newPage();
    await navigate(newer, next);
    correctness(await newer.evaluate(() => trial.start('worker')), 'north');
    await newer.close();
    correctness(await page.evaluate(() => trial.start('worker')), 'north');
    await page.evaluate(() => trial.retire('replacement'));
    missing = true;
    await assert.rejects(page.evaluate(() => trial.start('worker')), /Failed to fetch/);
    assert.deepEqual(loads, [oldFile, oldFile, oldFile]);
    assert.notEqual(nextFile, oldFile);
    return 'old generation answered after same-document navigation and deployment, then refused when removed';
  } finally {
    await context.close();
  }
}

async function history() {
  const { context, page } = await pageFor(profiles.unthrottled);
  try {
    await navigate(page, trialRoute('home', 'worker'));
    await page.evaluate(() => {
      window.marker = 'original document';
      window.restored = false;
      addEventListener('pageshow', event => { window.restored = event.persisted; });
    });
    correctness(await page.evaluate(() => trial.start('worker')), 'north');
    const before = await page.evaluate(() => trial.generation());
    await page.goto(host.address + '/away');
    await page.goBack({ waitUntil: 'commit' });
    const state = await page.evaluate(() => ({ marker: window.marker, restored: window.restored }));
    if (state.restored) {
      assert.equal(state.marker, 'original document');
      assert.equal(await page.evaluate(() => trial.generation()), before);
      correctness(await page.evaluate(request => trial.call(request), calls.picked), 'picked');
    }
    return state;
  } finally {
    await context.close();
  }
}

async function measure(label, run) {
  let timer;
  try {
    return await Promise.race([
      run(), new Promise((_, reject) => { timer = setTimeout(() => reject(Error(label + ' timed out')), 15000); }),
    ]);
  } catch (error) {
    findings.push({ check: label, error: error.message });
    console.error(label + ': ' + error.message);
    return null;
  } finally {
    clearTimeout(timer);
  }
}

try {
  const details = {
    chromium: browser.version(), platform: platform(), kernel: release(), cpu: cpus()[0].model,
    vcpu: cpus().length, bun: Bun.version, rounds, repeats, longCount, profiles,
  };
  const report = {
    details,
    variants: await measure('module parity', variants), refusals: await measure('loading refusals', loadingRefusals),
    deploy: await measure('generation deployment', deploy), history: await measure('back-forward cache', history),
    bytes: Object.fromEntries(Object.entries(host.rows).map(([route, row]) => [route, row.bytes])),
    timing: {}, competing: {}, faults: {},
  };
  for (const [name, profile] of Object.entries(profiles)) {
    report.timing[name] = { main: [], worker: [] };
    report.competing[name] = { main: [], worker: [] };
    for (let round = 0; round < rounds; round++) {
      for (const mode of round % 2 ? ['main', 'worker'] : ['worker', 'main']) {
        const label = name + '/' + mode + '/' + (round + 1);
        report.timing[name][mode].push(await measure(label + ' startup and calls', () => timing(profile, trialRoute('home', mode), mode)));
        report.competing[name][mode].push(await measure(label + ' competing input', () => competingInput(profile, mode)));
      }
      console.error(name + ' timing ' + (round + 1) + '/' + rounds);
    }
    report.faults[name] = [];
    for (let round = 0; round < rounds; round++) {
      report.faults[name].push(await measure(name + ' fault ' + (round + 1), () => faults(profile)));
    }
    console.error(name + ' complete');
  }
  for (const error of browserErrors) findings.push({ check: 'page error', error });
  report.findings = findings;
  console.log(JSON.stringify(report, null, 2));
  if (findings.length) process.exitCode = 1;
} finally {
  await browser.close();
  host.server.stop();
}
