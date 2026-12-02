import '../../web/bun-pin.mjs';
import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { mkdtemp, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { closeSync, constants, openSync, readSync } from 'node:fs';
import { thermalMonitor } from './thermal.mjs';
import { android, main } from './android.mjs';
import { markdown, summarize } from './report.mjs';

const serial = 'sentinel-device-selector';
const file = new TextEncoder().encode('module');
const digest = new Bun.CryptoHasher('sha256').update(file).digest('hex');
function minute(game) {
  return {
    game, firstFrameMs: 10, startMs: 20, elapsedMs: 60000, wasmSha256: digest, pageResolutionMs: 1, workerResolutionMs: 1,
    ticks: [20, 60019].map(at => ({ at, ms: 1, n: 1, input: true })), frames: [20, 60019].map(at => ({ at, ms: 1, submitMs: 1 })),
    routeSlots: Array(60).fill('run'), intervals: Array(3750).fill(16)
  };
}
async function setup(fn, modes = []) {
  const dir = await mkdtemp(join(tmpdir(), 'phone-sitting-'));
  const ctl = {
    now: 0, temp: 300, status: 0, running: true, mapping: '', launches: [], stops: [], polls: [], bounds: [],
    pages: ['drift', 'greybox', 'plant-life'].map(name => join(dir, name)), modes: new Set(modes)
  };
  const out = join(dir, 'rows');
  const serials = [serial, ...(modes.includes('two') ? ['second'] : [])];
  const waiters = new Set();
  const has = mode => ctl.modes.has(mode);
  const pause = (ms, signal) => {
    const d = Promise.withResolvers();
    const w = { at: ctl.now + ms, resolve: d.resolve };
    waiters.add(w);
    signal?.addEventListener('abort', () => { waiters.delete(w); d.reject(signal.reason); }, { once: true });
    return d.promise;
  };
  ctl.waiting = () => waiters.size;
  ctl.step = async (delta = 2000) => {
    ctl.now += delta;
    for (const w of waiters) if (w.at <= ctl.now) { waiters.delete(w); w.resolve(); }
    await Bun.sleep(0);
  };
  ctl.until = async ready => {
    while (!ready()) await new Promise(resolve => setImmediate(resolve));
  };
  async function post(url, route, body) {
    const endpoint = new URL(route, url);
    return fetch(endpoint, { method: 'POST', headers: { 'x-reading-key': url.hash.slice(1) }, body: body && JSON.stringify(body) });
  }
  ctl.post = async (url, reading = minute(ctl.game)) => {
    const staged = await post(url, '/reading', reading);
    if (staged.ok) {
      assert.equal(await Bun.file(out).exists(), ctl.launches.length > 1, 'stage until cleanup');
      assert.equal((await post(url, '/shown')).status, 204);
      await post(url, '/away');
    }
    return staged;
  };
  const command = async (name, args, { timeout } = {}) => {
    assert.equal(name, 'adb');
    if (args[0] === 'devices') return (has('none') ? [] : serials).map(s => s + ' device').join('\n');
    assert.deepEqual(args.slice(0, 2), ['-s', serial]);
    const op = args.slice(2).join(' ');
    if (op === 'get-devpath') return 'usb:1';
    if (op.startsWith('shell getprop')) return 'handset';
    if (op.startsWith('shell dumpsys package')) return 'versionName=99';
    if (op.startsWith('shell pidof')) return ctl.running ? '42' : '';
    if (op.startsWith('shell am force-stop')) { ctl.running = false; return ''; }
    if (op === 'shell dumpsys battery') {
      ctl.polls.push(ctl.now); ctl.bounds.push(timeout);
      if ((has('failed-read') || has('disconnect') && ctl.stops.length) && ctl.polls.length > 1) throw Error('read timed out');
      return 'temperature: ' + ctl.temp;
    }
    if (op === 'shell dumpsys thermalservice') {
      ctl.bounds.push(timeout);
      ctl.now += ctl.readCost ?? 0;
      return 'Thermal Status: ' + ctl.status;
    }
    if (op.startsWith('reverse --no-rebind')) { ctl.mapping = args.at(-1); return ''; }
    if (op === 'reverse --list') return ctl.mapping ? 'UsbFfs ' + ctl.mapping + ' ' + ctl.mapping : '';
    if (op.startsWith('reverse --remove')) {
      ctl.stops.push('mapping');
      if (has('stuck') || has('retry') && ctl.stops.filter(x => x === 'mapping').length === 1) return '';
      ctl.mapping = ''; return '';
    }
    if (op.startsWith('shell am start ')) return visit(args[args.indexOf('-d') + 1]);
    throw Error('unexpected stand-in command');
  };
  async function visit(address) {
    const url = new URL(address);
    if (url.pathname === '/finish') {
      ctl.stops.push('tab');
      if (has('stuck') || has('retry') && ctl.stops.filter(x => x === 'tab').length === 1) throw Error('navigation refused');
      await post(url, '/away');
    } else {
      ctl.launches.push(url); ctl.running = true;
      if (has('refused')) throw Error('launch refused');
      if (has('final-hot')) ctl.temp = 349;
    }
    return '';
  }
  const runtime = { env: { PATH: dir }, command, pause, now: () => ctl.now, };
  try {
    for (const path of ctl.pages) {
      await mkdir(path);
      await writeFile(join(path, 'bytes.json'), JSON.stringify({ game: path.split('/').pop(), profile: 'release', total: { raw: 6 } }));
      await writeFile(join(path, 'fixture.wasm'), file);
    }
    // Even an older driver that ignores the command double can reach only these stand-ins.
    await writeFile(join(dir, 'adb'), '#!/bin/sh\nexit 2\n', { mode: 0o755 });
    ctl.start = (extra = {}) => {
      ctl.game = 'drift';
      const run = android({ page: ctl.pages[0], out, port: 0, ...extra }, runtime);
      run.catch(e => { ctl.error = e; });
      return run;
    };
    ctl.rows = async () => (await readFile(out, 'utf8')).trim().split('\n').map(JSON.parse);
    ctl.runtime = runtime;
    return await fn(ctl);
  } finally { await rm(dir, { recursive: true, force: true }); }
}

// Exercise the receipt, cleanup, durable row and exit status together.
function capture(reading, refusal) {
  return setup(async d => {
    const run = d.start();
    await d.until(() => d.launches.length || d.error);
    const reply = await d.post(d.launches[0], reading);
    if (refusal) {
      assert.equal(reply.status, 400);
      await assert.rejects(run, refusal);
    } else {
      assert.equal(reply.status, 201);
      await run;
      return (await d.rows())[0];
    }
  });
}

test('two second monotonic polls begin before launch and each read has a bound', () => setup(async d => {
  d.readCost = 375;
  const run = d.start(); await d.until(() => d.launches.length || d.error);
  assert.deepEqual(d.polls, [0]);
  for (let i = 1; i <= 3; i++) await d.step(2000 * i - d.now);
  assert.deepEqual(d.polls, [0, 2000, 4000, 6000]);
  assert.deepEqual(d.bounds, Array(d.polls.length * 2).fill(1500));
  await d.post(d.launches[0]); await run;
  assert.match((await d.rows())[0].device.thermalLimit, /between.*polls/i);
}));
for (const mode of ['missed', 'failed-read', 'thermal', 'rise', 'interrupt', 'deadline', 'command']) test('first stop and verified cleanup on ' + mode, () => setup(async d => {
  if (mode === 'rise') d.temp = 273;
  const run = d.start(); await d.until(() => d.launches.length || d.error);
  if (mode === 'thermal') d.status = 1;
  if (mode === 'rise') d.temp = 323;
  if (mode === 'interrupt') process.emit('SIGINT');
  else if (mode === 'deadline') for (let n = 0; n < 90 && !d.error; n++) await d.step();
  else await d.step(mode === 'missed' ? 4100 : 2000);
  const code = { missed: 'POLL_DEADLINE', 'failed-read': 'POLL_FAILED', thermal: 'THERMAL_STATUS', rise: 'TEMPERATURE_RISE', interrupt: 'INTERRUPTED', deadline: 'READING_DEADLINE', command: 'launch refused' }[mode];
  await assert.rejects(run, e => (e.code ?? e.message) === code);
  assert.equal(d.mapping, ''); assert.equal(d.stops.filter(x => x === 'tab').length, 2);
  const row = (await d.rows())[0]; assert.equal(row.outcome.state, 'stopped');
  assert.throws(() => summarize(row), /stopped/);
}, [mode === 'command' ? 'refused' : mode, 'retry']));

test('34.9 before post and 35.0 after cleanup stops a 30.0 start', () => setup(async d => {
  const run = d.start(); await d.until(() => d.launches.length || d.error);
  await d.step(); d.temp = 350;
  await d.post(d.launches[0]); await assert.rejects(run, e => e.status === 75);
  const row = (await d.rows())[0];
  assert.deepEqual(row.device.thermal.map(s => s.c), [30, 34.9, 35]);
  assert.equal(row.outcome.state, 'stopped'); assert.throws(() => summarize(row), /stopped/);
}, ['final-hot']));
test('both outstanding cleanup actions are named beside the original thermal status', () => setup(async d => {
  const run = d.start(); await d.until(() => d.launches.length || d.error);
  d.status = 1; await d.step();
  await assert.rejects(run, e => e.status === 76 && /tab.*mapping/.test(e.message));
  assert.deepEqual((await d.rows())[0].outcome.outstanding, ['tab', 'mapping']);
}, ['stuck', 'disconnect']));
test('unselected or ambiguous phones never launch and a selected stopped browser is restored', async () => {
  for (const mode of ['none', 'two']) await setup(async d => { await assert.rejects(d.start(), /one connected/); assert.equal(d.launches.length, 0); }, [mode]);
  await setup(async d => {
    d.runtime.env.ANDROID_SERIAL = serial; d.running = false;
    const run = d.start(); await d.until(() => d.launches.length || d.error); await d.post(d.launches[0]); await run; assert.equal(d.running, false);
  }, ['two']);
});
test('the accepted device minute matches the file and spans the window', async () => {
  for (const change of [
    r => Object.assign(r, { ticks: [r.ticks[0]], intervals: [16], wasmSha256: null }),
    r => r.wasmSha256 = 'wrong', r => r.ticks.pop(), r => r.intervals.pop(), r => r.elapsedMs = 100,
  ]) {
    const r = minute('drift');
    change(r);
    await capture(r, /digest|minute|interval|timestamp/);
  }
});
test('three rounds rotate, secrets change, cooldown records both endings, and one summary closes the sitting', () => setup(async d => {
  const logs = [], old = console.log;
  console.log = (...args) => logs.push(args.join(' '));
  try {
    const run = d.start({ page: undefined, pages: d.pages.join(','), rounds: '3' });
    const order = ['drift', 'greybox', 'plant-life', 'greybox', 'plant-life', 'drift', 'plant-life', 'drift', 'greybox'];
    for (const [i, game] of order.entries()) {
      await d.until(() => d.launches.length > i || d.error);
      assert(!d.error, d.error?.message);
      d.temp = i === 0 ? 320 : 300;
      await d.post(d.launches[i], minute(game));
      if (i === 0) {
        await d.until(() => !d.mapping && d.polls.length === 2 && d.waiting() === 2);
        for (let poll = 0; poll < 90; poll++) await d.step();
      }
    }
    await run;
    const rows = await d.rows();
    assert.deepEqual(rows.map(r => r.game), order);
    assert.equal(new Set(d.launches.map(url => url.hash)).size, 9);
    assert.deepEqual(new Set(rows.slice(1).map(r => r.cooldown.reason)), new Set(['within 1 C', 'three minutes']));
    assert.equal(rows.find(row => row.cooldown?.reason === 'three minutes').cooldown.elapsedMs, 180000);
    assert.deepEqual(logs.filter(line => line.startsWith('PHONE ')).length, 1);
    assert.match(logs.find(line => line.startsWith('PHONE ')), /start=30.*peak=32.*end=30/);
  } finally { console.log = old; }
}));
test('dry and failed commands redact the selector from stdout and stderr', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'selector-'));
  try {
    await writeFile(join(dir, 'adb'), '#!/bin/sh\nif [ "$1" = devices ]; then echo "$ANDROID_SERIAL device"; else echo "$@" >&2; exit 2; fi\n', { mode: 0o755 });
    const env = { ...process.env, PATH: dir, ANDROID_SERIAL: serial };
    for (const dry of [true, false]) {
      const result = Bun.spawnSync([process.execPath, join(import.meta.dir, 'android.mjs'), '--page', dir, '--out', join(dir, 'out'), ...(dry ? ['--dry'] : [])], { env });
      const output = result.stdout.toString() + result.stderr.toString();
      assert.equal(result.exitCode === 0, dry);
      assert(!output.includes(serial), 'selector disclosed');
      assert.match(output, /redacted/);
    }
  } finally { await rm(dir, { recursive: true, force: true }); }
});

test('the rise is measured from the first page across cooldown and launch', () => setup(async d => {
  const run = d.start({ page: undefined, pages: d.pages.slice(0, 2).join(',') });
  await d.until(() => d.launches.length === 1 || d.error);
  d.temp = 310;
  await d.post(d.launches[0]);
  while (d.launches.length < 2 && !d.error) { await d.step(); await new Promise(resolve => setImmediate(resolve)); }
  d.temp = 350;
  await d.step();
  await assert.rejects(run, e => e.status === 75);
  const rows = await d.rows();
  assert.deepEqual(rows.map(r => r.outcome.state), ['completed', 'stopped']);
  assert.equal(rows[1].device.thermal[0].tenthsC, 300);
}));

test('a receipt cannot cancel a poll whose dispatch deadline has passed', () => setup(async d => {
  const run = d.start();
  await d.until(() => d.launches.length || d.error);
  d.now = 2100; // The receipt runs before the overdue timer gets its turn.
  await d.post(d.launches[0]);
  await assert.rejects(run, e => e.code === 'POLL_DEADLINE');
  const row = (await d.rows())[0];
  assert.equal(row.outcome.state, 'stopped');
  assert(row.device.thermal.some(p => p.error === 'POLL_DEADLINE'));
}));

test('a closing page waits through the scheduled poll and its read allowance', () => setup(async d => {
  const controller = new AbortController(), device = {thermal: []};
  let cost = 0;
  const shell = async ([, name]) => {
    if (cost) await d.runtime.pause(cost);
    return name === 'battery' ? 'temperature: 300' : 'Thermal Status: 0';
  };
  const monitor = thermalMonitor(shell, device, d.runtime, controller);
  await monitor.start();
  // Grey box's 6,000 ms and the garden's 6,027 ms gaps included a five-second sleep.
  for (const [costMs, dispatch] of [[1000, 0], [1027, 0], [1499, 49]]) {
    const target = device.thermal.length * 2000;
    if (d.now < target - 1400) await d.step(target - 1400 - d.now);
    const close = monitor.final();
    close.catch(() => {});
    cost = costMs;
    await d.step(target + dispatch - d.now);
    await d.step(cost - 1);
    await d.step(1);
    if (controller.signal.aborted) {
      const stop = monitor.stop();
      await d.step(cost);
      await Promise.all([close, stop]);
      throw controller.signal.reason;
    }
    await close;
    assert.equal(device.thermal.at(-1).endMs, target + dispatch + cost);
  }
  await monitor.stop();
}));

for (const late of ['interrupt', 'thermal']) test('a sitting stop during the committed append has its own row: ' + late, () => setup(async d => {
  const fifo = join(d.pages[0], '..', 'pipe');
  assert.equal(Bun.spawnSync(['mkfifo', fifo]).exitCode, 0);
  const fd = openSync(fifo, constants.O_RDWR | constants.O_NONBLOCK);
  try {
    const run = d.start({ out: fifo, rounds: late === 'thermal' ? '2' : '1' });
    await d.until(() => d.launches.length || d.error);
    await d.post(d.launches[0], { ...minute('drift'), padding: 'x'.repeat(256 * 1024) });
    const buffer = Buffer.alloc(8192), chunks = [];
    function drain() {
      try {
        const n = readSync(fd, buffer);
        chunks.push(Buffer.from(buffer.subarray(0, n)));
        return n;
      } catch (e) { if (e.code !== 'EAGAIN') throw e; return 0; }
    }
    await d.until(drain);
    if (late === 'interrupt') process.emit('SIGINT');
    else { d.status = 1; await d.step(); }
    let done = false;
    run.finally(() => { done = true; }).catch(() => {});
    await d.until(() => { drain(); return done; });
    while (drain()) {}
    await assert.rejects(run, e => e.status === (late === 'interrupt' ? 130 : 76));
    const rows = Buffer.concat(chunks).toString().trim().split('\n').map(JSON.parse);
    assert.deepEqual(rows.map(r => r.outcome.state), ['completed', 'stopped']);
    assert.equal(rows[1].scope, 'sitting');
    assert.equal(rows[1].outcome.reason, d.error.code);
    assert.equal(rows[1].outcome.status, d.error.status);
    assert.equal(d.launches.length, 1);
  } finally { closeSync(fd); }
}));

test('a thermal stop during cooldown belongs to the sitting', () => setup(async d => {
  const run = d.start({rounds: '2'});
  await d.until(() => d.launches.length || d.error);
  d.temp = 320;
  await d.post(d.launches[0]);
  await d.until(() => !d.mapping && d.polls.length === 2 && d.waiting() === 2);
  d.status = 1;
  await d.step();
  await assert.rejects(run, e => e.status === 76);
  const [page, stop] = await d.rows();
  assert.equal(page.outcome.state, 'completed');
  assert.equal(stop.scope, 'sitting');
  assert.equal(d.launches.length, 1);
}));

test('a missing output directory redacts the automatically selected phone at stderr', () => setup(async d => {
  const old = console.error, errors = [];
  console.error = (...args) => errors.push(args.join(' '));
  try {
    const cmd = main({ page: d.pages[0], out: join(d.pages[0], '..', 'missing', serial), port: 0 }, d.runtime);
    await d.until(() => d.launches.length);
    await d.post(d.launches[0], minute('drift'));
    assert.equal(await cmd, 1);
    assert.match(errors.join(' '), /ENOENT/);
    assert(!errors.join(' ').includes(serial), 'selector disclosed at stderr');
  } finally { console.error = old; }
}));

test('the minute sum admits exactly one millisecond in either direction', async () => {
  for (const diff of [-1.001, -1, 1, 1.001]) {
    const r = minute('drift');
    r.intervals[0] += diff;
    await capture(r, Math.abs(diff) > 1 && /within 1 ms/);
  }
});

test('a minute closing in a reported rest retains its last frame and labels the open rest', async () => {
  for (const [rest, lastTurn, tickGap, accepted] of [
    [true, true, 1, true], [true, true, 3801, true], [true, false, 1, false],
    [false, false, 1, false], [undefined, undefined, 1, false], [true, undefined, 10000, false]
  ]) {
    const r = minute('drift');
    for (const f of r.frames) f.restAfter = rest === undefined ? undefined : false;
    Object.assign(r.frames.at(-1), { at: r.startMs + 56200, restAfter: rest });
    Object.assign(r.ticks.at(-1), { at: r.startMs + r.elapsedMs - tickGap, resting: lastTurn });
    const row = await capture(r, !accepted && /timestamp/);
    if (accepted) {
      assert.deepEqual(row.frames, r.frames);
      assert.equal(summarize(row).closingRestMs, 3800);
      assert.match(markdown([summarize(row)]), /closing rest/i);
    }
  }
});

test('an incomplete route keeps its samples and has a separate report section', async () => {
  const r = minute('drift');
  r.routeSlots.fill('missed', 1, 3);
  const row = await capture(r);
  assert.equal(row.outcome.state, 'incomplete');
  assert.deepEqual(row.frames, r.frames);
  assert.deepEqual(row.ticks, r.ticks);
  const complete = summarize({...minute('greybox'), device: row.device});
  const partial = summarize(row);
  assert.deepEqual(partial.missedSlots, [1, 2]);
  const [tables, skipped] = markdown([partial, complete]).split('## Incomplete routes');
  assert(!tables.includes('drift'));
  assert.match(skipped, /drift.*1, 2/);
});

test('a new device minute supplies one result for every scheduled slot', async () => {
  for (const slots of [undefined, Array(59).fill('run'), Array(60).fill('queued')]) {
    await capture({...minute('drift'), routeSlots: slots}, /route slot/i);
  }
});
