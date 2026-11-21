import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { recordPhone } from './bar-attached.mjs';
import * as lab from './bar-readings.mjs';
const { readingsPath, recordLab } = lab;

const bar = new URL('../../apps/web-fixture/bar.toml', import.meta.url);
const driver = new URL('./bar-driver.mjs', import.meta.url);
const fixture = new URL('./bar-phone-receipt.json', import.meta.url);
const receipt = JSON.parse(readFileSync(fixture));
const definition = Bun.TOML.parse(readFileSync(bar, 'utf8'));
const routes = definition.route.filter(route => receipt.readings.some(row => row.route === route.name));
const fixtureBar = { ...definition, route: routes,
  measures: { ...definition.measures, lcp: { ...definition.measures.lcp, samples: receipt.samples_per_route } } };
const source = `[profiles.phone]
status = "pending"

[record]
date = "2026-11-20"
`;

let directory;
beforeAll(() => { directory = mkdtempSync(join(tmpdir(), 'exact-bar-record-')); });
afterAll(() => rmSync(directory, { recursive: true, force: true }));

function freshBar(name) {
  const path = join(directory, name + '.toml');
  writeFileSync(path, source);
  return path;
}

function readSummary(path) {
  const result = readFileSync(path, 'utf8');
  const start = result.indexOf('[profiles.phone.reading]');
  if (start < 0) throw Error('phone summary is missing');
  const lines = result.slice(start).split(/\n(?=\[record\])/, 1)[0].trimEnd().split('\n');
  if (lines.length > 60 || lines.some(line => line.length > 200)) {
    throw Error('phone summary exceeds 60 lines or 200 characters per line');
  }
  const actual = Bun.TOML.parse(result);
  const phone = actual.profiles.phone;
  expect({ ...actual, profiles: undefined }).toEqual({ ...Bun.TOML.parse(source), profiles: undefined });
  expect(phone.status).toBe('read on ' + receipt.device);
  return phone.reading;
}

// The recorder uses the repository's upper median after sorting. Count ranks
// directly on the raw samples, including tied observations.
function ranked(values) {
  for (const value of values) {
    if (values.filter(n => n < value).length <= Math.floor(values.length / 2) &&
        values.filter(n => n <= value).length > Math.floor(values.length / 2)) return value;
  }
  throw Error('expected observations');
}
const ms = value => Number(value.toFixed(3));
const range = values => [ranked(values), Math.min(...values), Math.max(...values)].map(ms);

function independentRows(readings) {
  return readings.map(row => {
    const shifts = Math.max(...row.samples.map(s => s.cls));
    const tasks = row.samples.flatMap(s => s.startup.tasks).filter(t => t.duration_ms > 50);
    const listeners = row.samples.filter(s => s.activation.last_listener_ms !== null)
      .map(s => s.activation.last_listener_ms - s.activation.first_paint_ms);
    const inputs = ['touch-cold', 'touch-warm', 'keyboard-cold', 'keyboard-warm'].map(kind => {
      const matches = row.interactions.filter(i => i.kind === kind);
      if (!matches.length) return [];
      const durations = matches.map(i => i.duration).filter(Number.isFinite);
      const presented = matches.map(i => i.presented_ms);
      return [ranked(durations), Math.max(...durations), ranked(presented), Math.max(...presented)].map(ms);
    });
    const disk = row.repeats.reduce((n, s) => n + Number(s.second.from_disk_cache && s.second.network_requests === 0), 0);
    const restored = row.repeats.reduce((n, s) => n + Number(s.back.restored), 0);
    const reason = row.repeats.every(s => s.back.cdp_reasons?.some(r => r.reason === 'HTTPStatusNotOK'))
      ? ' (HTTPStatusNotOK)' : '';
    return [row.route, range(row.samples.map(s => s.lcp)), shifts,
      `${disk}/${row.repeats.length}`, `${restored}/${row.repeats.length}${reason}`,
      [tasks.length, ms(Math.max(0, ...tasks.map(t => t.duration_ms)))],
      listeners.length ? range(listeners) : 'native link',
      ['presented', 'lost', 'unexposed'].map(status => row.early_presses.filter(p => p.status === status).length),
      inputs.some(row => row.length) ? inputs : [], 'pass'];
  });
}

function checkSummary(write, path) {
  expect(write(path, receipt, true, fixtureBar)).toBe(true);
  const persisted = readFileSync(path);
  const summary = readSummary(path);
  expect(write(path, receipt, true, fixtureBar)).toBe(true);
  if (!readFileSync(path).equals(persisted)) throw Error('recording the same receipt changed bytes');
  return summary;
}

test('records the phone facts once and agrees with independent counts over the receipt', () => {
  expect(readFileSync(fixture).length).toBeLessThan(6000);
  const summary = checkSummary(recordPhone, freshBar('summary'));
  expect(summary.routes).toEqual(independentRows(receipt.readings));
  const { hardware_concurrency, device_memory_gb, device_pixel_ratio, viewport } = receipt.readings[0].samples[0].context;
  const { latency, downloadThroughput, uploadThroughput } = receipt.applied['Network.emulateNetworkConditions'];
  expect(summary).toMatchObject({
    date: receipt.date, device: receipt.device, browser: receipt.browser, build_digest: receipt.build_digest,
    hardware_threads: hardware_concurrency, memory_gb: device_memory_gb, pixel_ratio: device_pixel_ratio,
    visual_viewport_css_px: [ms(viewport.visual_width), ms(viewport.visual_height)],
    not_read: receipt.not_read,
    applied_network: { rtt_ms: latency, down_kbps: downloadThroughput * 8 / 1000, up_kbps: uploadThroughput * 8 / 1000 },
  });
  expect(Object.keys(summary)).not.toContain('readings');
});

test('route verdicts use the table limits and expose a failed cache visit and lost press', () => {
  const path = freshBar('misses');
  const altered = structuredClone(receipt);
  const [counter, notfound] = altered.readings;
  counter.samples[0].lcp = definition.measures.lcp.max_ms + 1;
  counter.samples[0].cls = 0.01;
  counter.samples[0].startup.tasks.push({ duration_ms: 50 }, { duration_ms: 51 }, { duration_ms: 79 });
  counter.repeats[0].second.cache = false;
  counter.interactions[0].duration = definition.measures.inp.phone_max_ms + 1;
  counter.early_presses[0].status = 'lost';
  notfound.repeats[0].back.exact_owned_reasons.push('a present Exact reason');
  expect(recordPhone(path, altered, true, fixtureBar)).toBe(true);
  const [first, last] = readSummary(path).routes;
  expect(first[3]).toBe('1/2');
  expect(first[5]).toEqual([2, 79]);
  expect(first[7]).toEqual([1, 1, 0]);
  expect(first.at(-1)).toBe('fail: lcp, cls, inp, repeat');
  expect(last.at(-1)).toBe('fail: repeat');
});

function checkRefusal(write, path, input, diagnostic) {
  const before = readFileSync(path);
  let error;
  try { write(path, input, true, fixtureBar); } catch (caught) { error = caught; }
  if (!readFileSync(path).equals(before)) throw Error('a refused receipt rewrote bar-readings.toml');
  if (diagnostic) expect(error?.message).toContain(diagnostic);
  else expect(error).toBeUndefined();
}

test('non-Android, unnamed, partial and aborted receipts leave the bar byte-identical', () => {
  const path = freshBar('refusals');
  checkRefusal(recordPhone, path, { ...receipt, user_agent: 'HeadlessChrome' });
  checkRefusal(recordPhone, path, { ...receipt, device: undefined }, '--device');
  checkRefusal(recordPhone, path, { ...receipt, readings: receipt.readings.slice(0, 1) }, 'full phone');
  checkRefusal(recordPhone, path, { ...receipt, failures: ['reading aborted'] }, 'reading aborted');
});

test('--record-from refuses non-Android receipts without attaching or building', async () => {
  const path = join(directory, 'desktop.json');
  writeFileSync(path, JSON.stringify({ ...receipt, user_agent: 'HeadlessChrome' }));
  const before = readFileSync(bar);
  const beforeReadings = readFileSync(readingsPath);
  const child = Bun.spawn([process.execPath, driver.pathname, '--record-from', path], {
    stdout: 'pipe', stderr: 'pipe',
  });
  const [out, err, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  expect({ out, err, code }).toEqual({ out: expect.stringContaining('User-Agent does not say Android'), err: '', code: 0 });
  expect(readFileSync(bar).equals(before)).toBe(true);
  expect(readFileSync(readingsPath).equals(beforeReadings)).toBe(true);
});

async function seededWriter(anchor, replacement) {
  let code = await Bun.file(new URL('./bar-attached.mjs', import.meta.url)).text();
  for (const [from, to] of [[anchor, replacement], ["'./bar-driver.mjs'", JSON.stringify(driver.href)],
    ["'./bar-readings.mjs'", JSON.stringify(new URL('./bar-readings.mjs', import.meta.url).href)]]) {
    expect(code.split(from).length).toBe(2);
    code = code.replace(from, () => to);
  }
  const path = join(mkdtempSync(join(directory, 'seed-')), 'bar-attached.mjs');
  writeFileSync(path, code);
  return (await import(pathToFileURL(path).href)).recordPhone;
}

test('the size check refuses a writer that includes raw samples', async () => {
  const path = freshBar('raw-sample-seed');
  const anchor = 'const addition = phoneSummary(receipt, bar);';
  const mutant = await seededWriter(anchor,
    anchor + '\n  addition.push("raw_samples = " + JSON.stringify(JSON.stringify(receipt.readings)));');
  expect(() => checkSummary(mutant, path)).toThrow(/summary exceeds 60 lines or 200 characters/);
  expect(readFileSync(path, 'utf8')).toBe(source);
});

test('refusal checks catch writers that ignore the device or Android User-Agent', async () => {
  const anchor = "  if (typeof receipt.device !== 'string' || !receipt.device.trim()) throw Error('Pass --device with the name of the Android phone');";
  const withoutDevice = await seededWriter(anchor, "  receipt = { ...receipt, device: receipt.device || 'Unnamed Android' };");
  expect(() => checkRefusal(withoutDevice, freshBar('device-seed'), { ...receipt, device: undefined }, '--device'))
    .toThrow('a refused receipt rewrote bar-readings.toml');
  const withoutAndroid = await seededWriter('if (!record || !androidDevice(receipt.user_agent)) return false;',
    'if (!record) return false;');
  expect(() => checkRefusal(withoutAndroid, freshBar('android-seed'), { ...receipt, user_agent: 'HeadlessChrome' }))
    .toThrow('a refused receipt rewrote bar-readings.toml');
});

test('the byte comparison catches a writer whose summary depends on the previous recording', async () => {
  const anchor = 'const addition = phoneSummary(receipt, bar);';
  const mutant = await seededWriter(anchor, anchor +
    '\n  addition.push("seed_nonce = " + !readFileSync(path, "utf8").includes("seed_nonce = true"));');
  expect(() => checkSummary(mutant, freshBar('repeat-seed'))).toThrow('recording the same receipt changed bytes');
});

test('re-recording replaces a previous raw-sample table and preserves following tables', () => {
  const path = freshBar('legacy');
  const legacy = '[profiles.phone.reading]\nraw_samples = ' + JSON.stringify(readFileSync(fixture, 'utf8')) + '\n\n';
  writeFileSync(path, source.replace('[record]', legacy + '[record]'));
  expect(checkSummary(recordPhone, path).routes).toEqual(independentRows(receipt.readings));
  expect(readFileSync(path, 'utf8')).not.toContain('raw_samples');
});

test('a failed lab run leaves the readings intact', () => {
  const path = freshBar('lab-failure');
  expect(() => recordLab(path, { failures: ['missing sample'] }, 'fixture')).toThrow('lab run with failures');
  expect(readFileSync(path, 'utf8')).toBe(source);
});

const mac = { hardware: 'Mac test model; Test chip', os: 'macOS fixture', profile: 'mac' };
const linux = { hardware: 'Linux test model; Test chip', os: 'Linux fixture', profile: 'linux_test' };
const sample = { lcp: 232, cls: 0, parse_ms: 0, evaluation_ms: 4, interactions: [], declared_checks: 1, code_requests: [] };
const repeat = { second: { cache: true, request_ms: 0, network_requests: 0, transfer: 0 },
  back: { restored: true, persisted: true, exact_owned_reasons: [] } };
function labReceipt(host, lcp = 232) {
  const reading = { median: lcp, min: lcp - 4, max: lcp + 4, spread: 8 };
  return { ...host, date: '2026-11-20', browser: 'Chromium test', build_digest: 'test', failures: [],
    samples_per_route_profile: 5, documents: [], code: [], app_closure: { raw: 0, brotli: 0, script: 0, script_brotli: 0 },
    readings: [host.profile, 'mobile_lab'].map(profile => ({ route: 'marketing', profile, lcp: reading,
      cls: { median: 0, min: 0, max: 0, spread: 0 }, parse_ms: { median: 0, min: 0, max: 0, spread: 0 },
      evaluation_ms: { median: 4, min: 0, max: 8, spread: 8 },
      samples: [lcp, lcp, lcp, lcp - 4, lcp + 4].map(lcp => ({ ...sample, lcp })), repeats: Array(5).fill(repeat) })) };
}

test('a digit-leading hardware key survives a new record and an update', () => {
  const host = { ...linux, hardware: 'Test machine 7' };
  const key = lab.labHostKey(host);
  expect(key).toMatch(/^\d[a-f]/);
  const path = freshBar('digit-leading-host');
  recordLab(path, labReceipt(host), 'first', { firstRecord: true });
  recordLab(path, labReceipt(host, 228), 'second');
  const written = readFileSync(path, 'utf8');
  expect(written.match(new RegExp(`\\[lab\\."${key}"\\.record\\]`, 'g'))).toHaveLength(1);
  expect(lab.selectLabHost(Bun.TOML.parse(written), host).record.revision).toBe('second');
});

test('a first lab record requires an explicit flag and a known host cannot reset its ceilings', () => {
  const path = freshBar('first-lab');
  expect(() => recordLab(path, labReceipt(mac), 'first')).toThrow('--first-record');
  expect(readFileSync(path, 'utf8')).toBe(source);
  recordLab(path, labReceipt(mac), 'first', { firstRecord: true });
  const before = readFileSync(path, 'utf8');
  expect(() => recordLab(path, labReceipt(mac, 400), 'reset', { firstRecord: true })).toThrow('already recorded');
  expect(() => recordLab(path, labReceipt(mac, 400), 'regression')).toThrow('400 > 264');
  const missing = labReceipt(mac);
  missing.readings.pop();
  expect(() => recordLab(path, missing, 'incomplete')).toThrow('missing reading');
  expect(readFileSync(path, 'utf8')).toBe(before);
});

test('each lab host keeps its own rows, margins and paired limits through another host’s records', () => {
  const path = freshBar('lab-hosts');
  recordLab(path, labReceipt(linux, 196), 'linux', { firstRecord: true });
  const previous = readFileSync(path, 'utf8');
  const { record, reading, byte_reading } = lab.selectLabHost(Bun.TOML.parse(previous), linux);
  expect(reading.map(row => row.lcp.ceiling)).toEqual([228, 228]);
  expect(lab.timingFailures(labReceipt(mac).readings[1], reading[1], { evaluation: {} }, mac))
    .toEqual(['marketing/mobile_lab/lcp: 232 > 228']);
  recordLab(path, labReceipt(mac), 'mac', { firstRecord: true });
  recordLab(path, labReceipt(mac, 224), 'mac-again');
  const result = readFileSync(path, 'utf8');
  expect(result.startsWith(previous)).toBe(true);
  expect(lab.selectLabHost(Bun.TOML.parse(result), linux)).toEqual({ record, reading, byte_reading });
  const macRecord = lab.selectLabHost(Bun.TOML.parse(result), mac);
  expect(macRecord.reading.map(row => [row.profile, row.lcp.ceiling, row.cls.ceiling, row.parse_ms.ceiling, row.evaluation_ms.ceiling]))
    .toEqual([['mac', 256, 0, 0, 12], ['mobile_lab', 256, 0, 0, 12]]);
  const paired = { evaluation: { [lab.labHostKey(linux)]: { mobile_lab_median_ms: { marketing: 3 } } } };
  expect(lab.timingFailures(macRecord.reading[1], macRecord.reading[1], paired, mac)).toEqual([]);
  expect(lab.timingFailures(reading[1], reading[1], paired, linux)).toEqual(['marketing/mobile_lab/evaluation_ms: 4 > 3']);
  expect(() => lab.selectLabHost(Bun.TOML.parse(result), { ...mac, os: 'a different OS' })).toThrow('Missing reading');
  recordLab(path, labReceipt(linux, 192), 'linux-again');
  const final = readFileSync(path, 'utf8');
  expect(final.endsWith(result.slice(previous.length))).toBe(true);
  expect(lab.selectLabHost(Bun.TOML.parse(final), mac)).toEqual(macRecord);
});

test('input decomposition uses the slowest event and its own processing timestamps', () => {
  const input = { events: [
    { timeStamp: 1, processingStart: 9, processingEnd: 10, duration: 12 },
    { timeStamp: 20, processingStart: 23, processingEnd: 25, duration: 16 },
    { timeStamp: 30, processingStart: 31, processingEnd: 35, duration: 16 },
  ] };
  const expected = { input_delay_ms: 1, processing_ms: 4, presentation_wait_ms: 11 };
  const phases = lab.interactionPhases(input);
  expect(phases).toEqual(expected);
  const [first, second, last] = input.events;
  expect(lab.interactionPhases({ events: [first, second, { ...last, processingStart: 32 }] })).not.toEqual(expected);
  expect(() => lab.interactionPhases({ events: [{ ...last, processingStart: undefined }] })).toThrow('Event Timing');
});
