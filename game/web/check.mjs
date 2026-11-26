import assert from 'node:assert/strict';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { basename, resolve } from 'node:path';
import { chromium as choose } from '../../tools/browser/launch.mjs';
import { lifecycle } from './tests/lifecycle.mjs';
import { fix2Checks } from './tests/fix2.mjs';
import { roundChecks } from './tests/round.mjs';
import { acceptance, builtAborts, durableStore, seeds, tableFaults } from './tests/browser.mjs';
import { assertDeliveryReportComplete, assertMessagesRun, ownedCases } from './tests/messages.mjs';
import { Steps, limits, deadlineSeeds } from './tests/steps.mjs';
import { serve } from './build.mjs';
import { heardChecks } from './tests/heard.mjs';
import { startChecks, startServed } from './tests/start.mjs';

const seed = process.argv.includes('--seed') ? process.argv[process.argv.indexOf('--seed') + 1] : '';
assert(!seed || [...seeds, ...deadlineSeeds].includes(seed), 'unknown seeded failure');
const steps = new Steps(seed), started = performance.now();
let server, directory, report, child;
const run = (args, dist = directory) => steps.step(args.join(' '), 'command to exit successfully', limits.build, async () => {
  child = Bun.spawn(args, { stdout: 'inherit', stderr: 'inherit', env: { ...process.env, GAME_WEB_DIST: dist, CARGO_BUILD_JOBS: '4' } });
  assert.equal(await child.exited, 0, args.join(' ')); child = undefined;
});
try {
  await mkdir('game/web/dist', { recursive: true });
  directory = await mkdtemp(resolve('game/web/dist/run-'));
  const selected = choose({ needs: ['gpu'] });
  assert(!selected.unavailable, selected.unavailable);
  const served = [], faults = tableFaults(directory), policed = startServed(directory);
  server = serve(0, directory, async path => { served.push(path); return await faults(path) ?? await policed(path); });
  const origin = `http://127.0.0.1:${server.port}`;
  console.error(JSON.stringify({ step: 'server', port: server.port, directory: basename(directory) }));
  if (deadlineSeeds.includes(seed)) {
    await writeFile(`${directory}/index.html`, '<!doctype html><title>deadline seed</title>');
    const browser = await steps.launch(selected.executable, 'seed');
    const page = await browser.newPage();
    await page.goto(origin);
    if (seed === 'close-never-settles') await steps.close('seed');
    else await steps.group('seed', () => Promise.resolve());
    throw Error('seed was not refused');
  }
  await run(['bun', 'game/web/tests/wire.mjs']);
  // The layered example: a page's frames are a window's, and the ring draws them (LLP 1183.006 lane 0).
  await run(['bun', 'game/2d/tests/layered.mjs']);
  await run(['bun', 'game/post/tests/lit.mjs']);
  await run(['bun', 'game/3d/tests/page.mjs']);
  const checkStore = async (label, flags, result) => {
    await run(['bun', 'game/web/build.mjs', '--game', 'drift', ...flags, '--store'], `${directory}/kept`);
    const storeBrowser = await steps.launch(selected.executable, `${label}.durable-store`);
    await steps.group(`${label}.durable-store`, () => durableStore(storeBrowser, `${origin}/kept`));
    result.checks.push('durable-store');
    await steps.close(`${label}.durable-store`);
  };
  await run(['bun', 'game/web/build.mjs', '--game', 'drift', '--development', '--check']);
  let browser = await steps.launch(selected.executable, 'development');
  const development = await steps.group('development.acceptance', () => acceptance(browser, origin, '', 'development', directory, served));
  assert.equal(development.failures.length, 0, JSON.stringify(development.failures));
  await steps.close('development');
  await checkStore('development', ['--development', '--check'], development);
  console.log(JSON.stringify({ profile: 'development', checks: development.checks, failures: development.failures }));
  const runDelivery = async (label, flags) => {
    const begin = performance.now();
    await run(['bun', 'game/web/build.mjs', '--game', 'drift', ...flags]);
    assert.equal(JSON.parse(await readFile(`${directory}/bytes.json`, 'utf8')).seed, seed || null, 'a seeded build says so');
    // Whether a panic aborts at once is the built delivery's, whichever toolchain selected it.
    const aborts = await builtAborts(directory);
    // A page's start under other HTML: where its early worker comes from, a policy, and a start that fails (tests/start.mjs).
    browser = await steps.launch(selected.executable, `${label}.start`);
    const start = await steps.group(`${label}.start`, () => startChecks(browser, origin, directory, seed));
    console.log(JSON.stringify({ delivery: label, start }));
    assert(start.every(r => r.status === 'PASS'), JSON.stringify(start.filter(r => r.status !== 'PASS')));
    await steps.close(`${label}.start`);
    browser = await steps.launch(selected.executable, `${label}.fixes`);
    const fixes = await steps.group(`${label}.fixes`, () => fix2Checks(browser, origin));
    console.log(JSON.stringify({ delivery: label, fixes }));
    assert(fixes.every(r => r.status === 'PASS'), JSON.stringify(fixes.filter(r => r.status !== 'PASS')));
    await steps.close(`${label}.fixes`);
    browser = await steps.launch(selected.executable, `${label}.round`);
    const round = await steps.group(`${label}.round`, () => roundChecks(browser, origin, aborts));
    console.log(JSON.stringify({ delivery: label, round }));
    assert(round.every(r => r.status === 'PASS'), JSON.stringify(round.filter(r => r.status !== 'PASS')));
    await steps.close(`${label}.round`);
    const visibility = await steps.group(`${label}.lifecycle`, () => lifecycle(selected.executable, origin, steps));
    console.log(JSON.stringify({ delivery: label, visibility }));
    browser = await steps.launch(selected.executable, label);
    const result = await steps.group(`${label}.acceptance`, () => acceptance(browser, origin, seed, 'release', directory, served));
    assert.equal(result.failures.length, 0, JSON.stringify(result.failures));
    assert.deepEqual(result.refusals, development.refusals, `development and ${label} delivery refusals show the same sentence`);
    assert.deepEqual(result.messages, development.messages, `development and ${label} delivery message replies match`);
    const bytes = JSON.parse(await readFile(`${directory}/bytes.json`, 'utf8')), version = browser.version();
    await steps.close(label);
    await checkStore(label, flags, result);
    // The sounding page, on the same toolchain: what a game with sound is heard to do.
    await run(['bun', 'game/web/build.mjs', '--game', 'sounding', ...flags], `${directory}/sounding`);
    browser = await steps.launch(selected.executable, `${label}.sound`);
    const sound = await steps.group(`${label}.sound`, () => heardChecks(browser, origin, served));
    console.log(JSON.stringify({ delivery: label, sound: sound.results }));
    assert(sound.results.every(r => r.status === 'PASS'), JSON.stringify(sound.results.filter(r => r.status !== 'PASS')));
    await steps.close(`${label}.sound`);
    await run(['bun', 'game/web/build.mjs', '--game', 'host-count', ...flags], `${directory}/bridge`);
    browser = await steps.launch(selected.executable, `${label}.bridge`);
    const bridgePage = await browser.newPage();
    const messages = JSON.parse(await readFile('game/web/messages.json', 'utf8'));
    const bridge = await steps.group(`${label}.bridge`, () => ownedCases({ page: bridgePage, origin }, messages, 'bridge'));
    await bridgePage.close(); await steps.close(`${label}.bridge`);
    console.log(JSON.stringify({ delivery: label, bridge }));
    assertMessagesRun(messages, { '': Object.keys(result.messages), sound: Object.keys(sound.record.messages ?? {}), bridge: Object.keys(bridge) });
    const heard = JSON.parse(await readFile(`${directory}/sounding/bytes.json`, 'utf8'));
    const soundBytes = { files: heard.files, total: heard.total, adds: { raw: heard.total.raw - bytes.total.raw, gzip: heard.total.gzip - bytes.total.gzip, brotli: heard.total.brotli - bytes.total.brotli }, mixer: heard.mixer };
    return { result, start, fixes, round, visibility, bytes, version, sound: { ...sound.record, bytes: soundBytes }, elapsedMs: Math.round(performance.now() - begin) };
  };
  const nightly = await runDelivery('release', ['--check', ...(seed ? ['--seed', seed] : [])]);
  const stableRun = await runDelivery('stable', ['--toolchain', 'stable', '--check', ...(seed ? ['--seed', seed] : [])]);
  const stable = { ...stableRun.result, start: stableRun.start, fixes: stableRun.fixes, round: stableRun.round, visibility: stableRun.visibility, bytes: stableRun.bytes, sound: stableRun.sound, elapsedMs: stableRun.elapsedMs };
  report = { status: (nightly.result.failures.length || stableRun.result.failures.length) ? 'FAIL' : 'PASS', seed, browser: nightly.version, development: { checks: development.checks, failures: development.failures }, ...nightly.result, start: nightly.start, fixes: nightly.fixes, round: nightly.round, visibility: nightly.visibility, bytes: nightly.bytes, sound: nightly.sound, nightlyMs: nightly.elapsedMs, stable };
  assertDeliveryReportComplete(report);
  if (process.argv.includes('--record')) await writeFile('game/web/measurements.json', JSON.stringify(report, null, 2) + '\n');
  console.log(JSON.stringify(report));
  if (report.status !== 'PASS') process.exitCode = 1;
} catch (error) {
  console.error(JSON.stringify({ status: 'FAIL', seed, reason: String(error) }));
  process.exitCode = 1;
} finally {
  const cleanup = [
    () => steps.lifecycleCleanup?.(),
    () => (steps.child || steps.directory) && steps.close('cleanup'),
    () => child && steps.step('cleanup.command', 'owned command to exit', limits.cleanup, async () => { child.kill('SIGKILL'); await child.exited; }, true),
    () => steps.step('cleanup.server', 'HTTP connections to close', limits.cleanup, () => server?.stop(true), true),
    () => steps.step('cleanup.files', 'run directory removal', limits.cleanup, () => directory && rm(directory, { recursive: true, force: true }), true),
  ];
  let clean = true;
  for (const release of cleanup) try { await release(); } catch (error) {
    console.error(JSON.stringify({ status: 'FAIL', cleanup: 'FAIL', reason: String(error) }));
    process.exitCode = 1; clean = false;
  }
  console.log(JSON.stringify({ status: process.exitCode ? 'FAIL' : 'PASS', cleanup: clean ? 'PASS' : 'FAIL', elapsedMs: Math.round(performance.now() - started) }));
}
process.exit(process.exitCode ?? 0);
