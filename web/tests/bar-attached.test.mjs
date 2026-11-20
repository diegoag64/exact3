import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { chromium, chromiumSandboxArgs } from '../../tools/browser/launch.mjs';
import { armEventTiming, attachedOptions, openDevTools, readInteraction, recordPhone, withAttachedPage } from './bar-attached.mjs';

const barPath = new URL('../../apps/web-fixture/bar.toml', import.meta.url);
let dir, chrome, endpoint, control, sentinel, server, measurement;

async function version() {
  for (let n = 0; n < 200 && chrome.exitCode === null; n++) {
    const port = (await Bun.file(join(dir, 'DevToolsActivePort')).text().catch(() => '')).split('\n')[0];
    if (port) {
      endpoint = 'http://127.0.0.1:' + port;
      const response = await fetch(endpoint + '/json/version').catch(() => null);
      if (response?.ok) return response.json();
    }
    await Bun.sleep(25);
  }
  throw Error('Local Chrome did not publish DevToolsActivePort');
}

async function sentinelState() {
  const { result } = await control.send('Runtime.evaluate', {
    expression: '({url:location.href,id:self.documentId,kept:localStorage.getItem("sentinel")})',
    returnByValue: true,
  }, sentinel.sessionId);
  return result.value;
}

beforeAll(async () => {
  dir = mkdtempSync(join(tmpdir(), 'exact-bar-attach-'));
  server = Bun.serve({ hostname: '127.0.0.1', port: 0,
    fetch: () => new Response('<script>self.documentId=crypto.randomUUID();localStorage.setItem("sentinel","kept")</script>',
      { headers: { 'content-type': 'text/html' } }) });
  measurement = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const page = new URL(request.url).search ? '<p data-testid="product-list">Storage</p>' :
      '<a data-testid="filter-storage" href="?category=storage">Storage</a>';
    return new Response(page, { headers: { 'content-type': 'text/html' } });
  } });
  const { executable, unavailable } = chromium({ needs: ['perf', 'bfcache'] });
  if (unavailable) throw Error(unavailable);
  chrome = Bun.spawn([executable, '--headless=new', '--remote-debugging-port=0',
    '--no-first-run', '--no-default-browser-check', ...chromiumSandboxArgs(),
    '--user-data-dir=' + dir, 'about:blank'], { stdout: 'ignore', stderr: 'inherit' });
  const browser = await version();
  control = await openDevTools(browser.webSocketDebuggerUrl);
  const { targetId } = await control.send('Target.createTarget', { url: server.url.href });
  sentinel = { targetId, ...(await control.send('Target.attachToTarget', { targetId, flatten: true })) };
  for (let n = 0; n < 100; n++) {
    if ((await sentinelState())?.id) return;
    await Bun.sleep(20);
  }
  throw Error('The browser sentinel did not finish loading');
});

afterAll(async () => {
  control?.close();
  if (chrome && chrome.exitCode === null) chrome.kill();
  if (chrome) await chrome.exited;
  measurement?.stop(true);
  server?.stop(true);
  if (dir) rmSync(dir, { recursive: true, force: true });
});

function options(extra = []) {
  return ['--attach', endpoint, '--origin', measurement.url.href, '--output', join(dir, 'reading.json'), ...extra];
}

async function ownedTargets(drive, failure = false) {
  const before = await sentinelState();
  const { targetInfos: existing } = await control.send('Target.getTargets');
  const config = attachedOptions(options(['--device', 'local stand-in']));
  const phone = Bun.TOML.parse(readFileSync(barPath, 'utf8')).profiles.phone;
  let owned;
  const reading = drive(config, phone, '', async page => {
    owned = page.targetId;
    expect(page.settings['Emulation.setCPUThrottlingRate']).toEqual({ rate: 1 });
    expect(page.settings['Emulation.setDeviceMetricsOverride']).toBeNull();
    expect(page.settings['Network.emulateNetworkConditions']).toEqual({
      offline: false, latency: 150, downloadThroughput: 200000, uploadThroughput: 93750, connectionType: 'cellular3g',
    });
    expect(existing.some(row => row.targetId === owned)).toBe(false);
    const { errorText } = await page.call('Page.navigate', { url: config.origin.href });
    if (errorText) throw Error(errorText);
    for (let n = 0; n < 100; n++) {
      if (await page.evaluate(`location.origin === ${JSON.stringify(config.origin.origin)}`)) break;
      await Bun.sleep(20);
    }
    await page.evaluate('localStorage.setItem("fixture", "discardable")');
    expect(await page.evaluate('localStorage.getItem("fixture")')).toBe('discardable');
    await page.cold();
    expect(await page.evaluate('localStorage.getItem("fixture")')).toBeNull();
    if (failure) throw Error('reading aborted');
  });
  if (failure) await expect(reading).rejects.toThrow('reading aborted');
  else await reading;
  const { targetInfos } = await control.send('Target.getTargets');
  expect(owned).toBeTruthy();
  if (targetInfos.some(row => row.targetId === owned)) throw Error('the owned tab remained open');
  if (!targetInfos.some(row => row.targetId === sentinel.targetId)) throw Error('the sentinel tab was closed');
  const after = await sentinelState().catch(error => {
    if (error.protocol && error.message.includes('Session with given id not found')) {
      throw Error('the sentinel tab was closed', { cause: error });
    }
    throw error;
  });
  expect(after).toEqual(before);
  expect(before).toEqual({ url: server.url.href, id: expect.any(String), kept: 'kept' });
}

function refused(parse) {
  expect(() => parse(options())).toThrow('--device');
}

async function leavesBarUnchanged(write, path) {
  const before = readFileSync(path);
  const receipt = { device: 'local stand-in', user_agent: 'HeadlessChrome', readings: [] };
  await write(path, receipt, true);
  if (!readFileSync(path).equals(before)) throw Error('a non-Android run rewrote bar.toml');
}

async function seed(from, to) {
  const path = new URL('./bar-attached.mjs', import.meta.url);
  let code = await Bun.file(path).text();
  for (const [anchor, replacement] of [[from, to], ["'./bar-driver.mjs'", JSON.stringify(new URL('./bar-driver.mjs', path).href)],
    ["new URL('../../apps/web-fixture/bar.toml', import.meta.url)", `new URL(${JSON.stringify(barPath.href)})`]]) {
    expect(code.split(anchor).length).toBe(2);
    code = code.replace(anchor, () => replacement);
  }
  const copy = join(mkdtempSync(join(dir, 'seed-')), 'bar-attached.mjs');
  writeFileSync(copy, code);
  return import(pathToFileURL(copy).href);
}

test('an attached reading closes its tab and preserves the sentinel URL and document', async () => {
  await ownedTargets(withAttachedPage);
});

test('an aborted attached reading closes its tab and rejects leaving it open', async () => {
  await ownedTargets(withAttachedPage, true);
  const mutant = await seed('await closeTarget();', 'await Promise.resolve();');
  await expect(ownedTargets(mutant.withAttachedPage, true)).rejects.toThrow('the owned tab remained open');
});

test('an attached reading requires --device and rejects an implicit device', async () => {
  const child = Bun.spawn([process.execPath, new URL('./bar-driver.mjs', import.meta.url).pathname, ...options()],
    { stdout: 'ignore', stderr: 'pipe' });
  const diagnostic = await new Response(child.stderr).text();
  expect(await child.exited).toBe(1);
  expect(diagnostic).toContain('Pass --device');
  refused(attachedOptions);
  const mutant = await seed("const device = value('--device');", "const device = 'local stand-in';");
  expect(() => refused(mutant.attachedOptions)).toThrow();
});

test('only an Android reading can record and the non-Android refusal rejects unconditional recording', async () => {
  await leavesBarUnchanged(recordPhone, barPath);
  const copy = join(dir, 'bar.toml');
  writeFileSync(copy, readFileSync(barPath));
  const mutant = await seed('if (!record || !androidDevice(receipt.user_agent)) return false;', 'if (!record) return false;');
  await expect(leavesBarUnchanged(mutant.recordPhone, copy)).rejects.toThrow('a non-Android run rewrote bar.toml');
});

test('a named Android reading replaces only the phone reading in a copy of the bar', () => {
  const copy = join(dir, 'android-bar.toml');
  const original = Bun.TOML.parse(readFileSync(barPath, 'utf8'));
  writeFileSync(copy, readFileSync(barPath));
  const receipt = { device: 'Android fixture', user_agent: 'Mozilla/5.0 (Android 13)', readings: [{ route: 'counter', lcp: 200 }] };
  expect(() => recordPhone(copy, { ...receipt, device: '' }, true)).toThrow('--device');
  expect(readFileSync(copy).equals(readFileSync(barPath))).toBe(true);
  expect(recordPhone(copy, receipt, true)).toBe(true);
  expect(recordPhone(copy, { ...receipt, readings: [{ route: 'counter', lcp: 204 }] }, true)).toBe(true);
  const actual = Bun.TOML.parse(readFileSync(copy, 'utf8'));
  expect(actual.profiles.phone.status).toBe('read on Android fixture');
  expect(actual.profiles.phone.reading.routes).toEqual([{ route: 'counter', lcp: 204 }]);
  actual.profiles.phone = original.profiles.phone;
  expect(actual).toEqual(original);
});

test('HTTP tab creation works when the browser refuses Target.createTarget', async () => {
  const refused = await seed("'Target.createTarget'", "'Target.unavailable'");
  await ownedTargets(refused.withAttachedPage);
});

test('a native link keeps its Event Timing from the source document and measures the destination outcome', async () => {
  const config = attachedOptions(options(['--device', 'local stand-in']));
  const phone = Bun.TOML.parse(readFileSync(barPath, 'utf8')).profiles.phone;
  const route = { name: 'products', interaction: [
    { measure: 'inp', op: 'tap', target: 'filter-storage', outcome: 'product-list' },
  ] };
  async function check(readInput) {
    await withAttachedPage(config, phone, '', async page => {
      await armEventTiming(page);
      await page.call('Page.navigate', { url: config.origin.href });
      for (let n = 0; n < 100; n++) {
        if (await page.evaluate('!!document.querySelector("a")')) break;
        await Bun.sleep(20);
      }
      const reading = await readInput(page, route, false, true, false);
      expect(reading.outcome.text).toBe('Storage');
      expect(reading.presented_ms).toBeGreaterThan(phone.rtt_ms);
      if (!Number.isFinite(reading.duration)) throw Error('source document Event Timing was discarded');
      expect(reading.event_count).toBeGreaterThan(0);
    });
  }
  await check(readInteraction);
  const mutant = await seed('entry.time_origin === before.origin', 'entry.time_origin === outcomeOrigin');
  await expect(check(mutant.readInteraction)).rejects.toThrow('source document Event Timing was discarded');
});

test('the tab ownership check rejects closing all tabs', async () => {
  const mutant = await seed('await closeTarget();', `
    await closeTarget();
    for (const target of (await browser.send('Target.getTargets')).targetInfos) {
      if (target.type === 'page') await browser.send('Target.closeTarget', { targetId: target.targetId });
    }
  `);
  await expect(ownedTargets(mutant.withAttachedPage)).rejects.toThrow('the sentinel tab was closed');
});
