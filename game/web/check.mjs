import assert from 'node:assert/strict';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { basename, resolve } from 'node:path';
import { chromium as choose } from '../../tools/browser/launch.mjs';
import { lifecycle } from './tests/lifecycle.mjs';
import { fix2Checks } from './tests/fix2.mjs';
import { roundChecks } from './tests/round.mjs';
import { acceptance, builtAborts, panicCase, refusalCases, seeds, tableFaults } from './tests/browser.mjs';
import { Steps, limits, deadlineSeeds } from './tests/steps.mjs';
import { serve } from './build.mjs';

const seed = process.argv.includes('--seed') ? process.argv[process.argv.indexOf('--seed') + 1] : '';
assert(!seed || [...seeds, ...deadlineSeeds].includes(seed), 'unknown seeded failure');
const steps = new Steps(seed), started = performance.now();
let server, directory, report, child;
const run = args => steps.step(args.join(' '), 'command to exit successfully', limits.build, async () => {
  child = Bun.spawn(args, { stdout: 'inherit', stderr: 'inherit', env: { ...process.env, GAME_WEB_DIST: directory, CARGO_BUILD_JOBS: '4' } });
  assert.equal(await child.exited, 0, args.join(' ')); child = undefined;
});
try {
  await mkdir('game/web/dist', { recursive: true });
  directory = await mkdtemp(resolve('game/web/dist/run-'));
  const selected = choose({ needs: ['gpu'] });
  assert(!selected.unavailable, selected.unavailable);
  const served = [], faults = tableFaults(directory); server = serve(0, directory, path => { served.push(path); return faults(path); });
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
  await run(['bun', 'game/web/build.mjs', '--development', '--check']);
  let browser = await steps.launch(selected.executable, 'development');
  const development = await steps.group('development.acceptance', () => acceptance(browser, origin, '', 'development', directory, served));
  console.log(JSON.stringify({ profile: 'development', checks: development.checks, failures: development.failures }));
  assert.equal(development.failures.length, 0, JSON.stringify(development.failures));
  await steps.close('development');
  await run(['bun', 'game/web/build.mjs', '--check', ...(seed ? ['--seed', seed] : [])]);
  assert.equal(JSON.parse(await readFile(`${directory}/bytes.json`, 'utf8')).seed, seed || null, 'a seeded build says so');
  // Whether a panic aborts at once is the built delivery's, whichever toolchain selected it.
  const aborts = await builtAborts(directory);
  browser = await steps.launch(selected.executable, 'fixes');
  const fixes = await steps.group('fixes.acceptance', () => fix2Checks(browser, origin));
  console.log(JSON.stringify({ fixes }));
  assert(fixes.every(r => r.status === 'PASS'), JSON.stringify(fixes.filter(r => r.status !== 'PASS')));
  await steps.close('fixes');
  browser = await steps.launch(selected.executable, 'round');
  const round = await steps.group('round.acceptance', () => roundChecks(browser, origin, aborts));
  console.log(JSON.stringify({ round }));
  assert(round.every(r => r.status === 'PASS'), JSON.stringify(round.filter(r => r.status !== 'PASS')));
  await steps.close('round');
  const visibility = await steps.group('lifecycle.acceptance', () => lifecycle(selected.executable, origin, steps));
  console.log(JSON.stringify({ visibility }));
  browser = await steps.launch(selected.executable, 'release');
  const result = await steps.group('release.acceptance', () => acceptance(browser, origin, seed, 'release', directory, served));
  assert.deepEqual(result.refusals, development.refusals, 'development and delivery refusals show the same sentence');
  const bytes = JSON.parse(await readFile(`${directory}/bytes.json`, 'utf8')), version = browser.version();
  await steps.close('release');
  // The panic and refusal cases again, on the stable opt-out: there a delivery behaves as before.
  await run(['bun', 'game/web/build.mjs', '--toolchain', 'stable', '--check', ...(seed ? ['--seed', seed] : [])]);
  browser = await steps.launch(selected.executable, 'stable');
  const stableAborts = await builtAborts(directory);
  const stable = await steps.group('stable.refusals', async () => ({ ...await refusalCases(browser, origin, 'release', stableAborts, served), panic: await panicCase(browser, origin, 'release', stableAborts) }));
  assert.deepEqual(stable.refusals, development.refusals, 'development and stable delivery refusals show the same sentence');
  await steps.close('stable');
  report = { status: result.failures.length ? 'FAIL' : 'PASS', seed, browser: version, development: { checks: development.checks, failures: development.failures }, ...result, stable, fixes, round, visibility, bytes };
  if (process.argv.includes('--record')) await writeFile('game/web/measurements.json', JSON.stringify(report, null, 2) + '\n');
  console.log(JSON.stringify(report));
  if (result.failures.length) process.exitCode = 1;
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
