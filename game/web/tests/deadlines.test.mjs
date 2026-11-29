import { assertBunVersion } from '../bun-pin.mjs';
assertBunVersion();
import assert from 'node:assert/strict';
import { test } from 'bun:test';
import { access, chmod, mkdir, mkdtemp, readdir, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { signingCopyOf } from './steps.mjs';

const absent = async path => assert.rejects(access(path), error => error.code === 'ENOENT', `${path}: removed`);
const gone = pid => assert.throws(() => process.kill(pid, 0), error => error.code === 'ESRCH', `owned process ${pid} is reaped`);
const signalPoint = (event, point) => point !== undefined && event.step === point;
test('only a named lifecycle event requests a process signal', () => {
  const check = matches => {
    assert(matches({ step: 'ready' }, 'ready'));
    assert(!matches({ step: 'ready' }, 'closing'));
    assert(!matches({ cleanup: 'PASS' }, undefined), 'unnamed events cannot request a signal');
  };
  check(signalPoint);
  assert.throws(() => check((event, point) => event.step === point), /unnamed events cannot request a signal/);
});
const collect = async (stream, each) => {
  let text = '', pending = '';
  for await (const chunk of stream) {
    pending += new TextDecoder().decode(chunk);
    const lines = pending.split('\n'); pending = lines.pop();
    for (const line of lines) {
      text += line + '\n';
      if (line.startsWith('{')) { try { each(JSON.parse(line)); } catch (error) { if (!(error instanceof SyntaxError)) throw error; } }
    }
  }
  return text + pending;
};
async function childCheck(args, { at, again, status = 143, cleanup = 'PASS', signing = 'gone', env = {} } = {}) {
  const child = Bun.spawn(args, { stdout: 'pipe', stderr: 'pipe', env: { ...process.env, CARGO_BUILD_JOBS: '4', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0', ...env } });
  const events = []; let sent = false, repeated = false;
  const each = event => {
    events.push(event);
    if (signalPoint(event, at) && !sent) { sent = true; child.kill('SIGTERM'); }
    if (signalPoint(event, again) && sent && !repeated) { repeated = true; child.kill('SIGINT'); }
  };
  // A watchdog for a hung check, not a performance assertion. The model holds the limits.
  const watchdog = setTimeout(() => child.kill('SIGKILL'), 60000), start = performance.now();
  const [code, out, err] = await Promise.all([child.exited, collect(child.stdout, each), collect(child.stderr, each)]);
  clearTimeout(watchdog);
  assert.equal(code, status, `${args.join(' ')}\n${err}`);
  if (at) assert(sent, 'the requested interruption point ran');
  if (again) assert(repeated, 'the second signal reached cleanup');
  assert.match(out, new RegExp(`"cleanup":"${cleanup}"`), err);
  for (const event of events.filter(event => event.pid && event.profile && event.step.endsWith('.process'))) {
    gone(event.pid); gone(-event.pid); await absent(event.profile);
    const evidence = events.find(row => row.step.endsWith('.released') && row.pid === event.pid);
    assert(evidence, 'every launched browser reports its signing ownership, even without a connection');
    assert.equal(evidence.signing.status, signing, 'signing ownership is reported explicitly');
    if (evidence.signing.path) await absent(evidence.signing.path);
  }
  for (const event of events.filter(event => event.port)) {
    await assert.rejects(fetch(`http://127.0.0.1:${event.port}`, { signal: AbortSignal.timeout(1000) }), 'owned server stopped');
    if (event.directory) await absent(event.step === 'server' ? resolve('game/web/dist', event.directory) : event.directory);
  }
  for (const event of events.filter(event => ['ignores-term', 'safari.process'].includes(event.step))) { gone(event.pid); gone(-event.pid); }
  console.log(JSON.stringify({ child: args.slice(1), status: code, milliseconds: Math.round(performance.now() - start), left: signing === 'gone' ? [] : ['signing ownership unknown'] }));
  return { events, err, out };
}

for (const seed of ['never-settles', 'page-never-settles', 'close-never-settles', 'launch-never-settles']) {
  test(`the real game check refuses ${seed} and releases every owned resource`, async () => {
    const { err } = await childCheck([process.execPath, 'game/web/check.mjs', '--seed', seed], { status: 1 });
    assert.match(err, /deadline/);
  }, 65000);
}
test('SIGTERM after browser spawn owns cleanup before any connection exists', async () => {
  const { events } = await childCheck([process.execPath, 'game/web/check.mjs', '--seed', 'never-settles'], { at: 'seed.process' });
  assert(!events.some(event => event.step === 'seed.connection'), 'interrupted startup never opens a connection');
}, 65000);
test('a second signal changes status without cutting GPU cleanup', async () => {
  await childCheck([process.execPath, 'gpu/web/check.mjs', '--fix', 'all'], { at: 'browser.process', again: 'browser.closing', status: 130 });
}, 65000);
test('a signal during ordinary cleanup cannot exit zero', async () => {
  await childCheck([process.execPath, 'game/web/tests/owner-child.mjs', 'ordinary-cleanup'], { at: 'ordinary-cleanup.closing' });
}, 65000);
for (const [mode, at] of [['safari', 'safari.session'], ['ignores-term', 'ignores-term'], ['profile-removal', 'fixture.ready']]) {
  test(`the real ${mode} child releases its process, server and directories`, async () => {
    const { events } = await childCheck([process.execPath, 'game/web/tests/owner-child.mjs', mode], { at });
    if (mode === 'safari') {
      assert(events.some(event => event.step === 'stand-in.session-released'), 'the same Safari path deletes its session');
      assert(events.some(event => event.step === 'stand-in.exit' && event.session === false), 'driver exits after deleting its session');
    }
  }, 65000);
}

test('empty, failed and timed-out signing inspections are unknown and refused', async () => {
  assert.equal((await signingCopyOf(1, '/absent', () => new Promise(() => {}), {}, 5)).status, 'unknown');
  for (const result of [{ stdout: '' }, { error: Error('failed'), stdout: 'p1\nn/file' }, { error: Error('timeout'), stdout: '' }]) {
    const evidence = await signingCopyOf(1, '/absent', async () => result);
    assert.equal(evidence.status, 'unknown');
    assert.throws(() => assert.equal(evidence.status, 'gone'));
  }
});
test('the real check fails and names unknown signing ownership when its inspection returns nothing', async () => {
  if (process.platform !== 'darwin') return;
  const directory = await mkdtemp(join(tmpdir(), 'empty-signing-inspection-'));
  try {
    const executable = join(directory, 'lsof');
    await writeFile(executable, '#!/bin/sh\nexit 0\n'); await chmod(executable, 0o755);
    const { err, out } = await childCheck([process.execPath, 'game/web/check.mjs', '--seed', 'never-settles'], {
      status: 1, cleanup: 'FAIL', signing: 'unknown', env: { PATH: `${directory}:${process.env.PATH}` },
    });
    assert.match(err, /signing (?:copy|ownership) unknown/);
    const result = out.split('\n').filter(Boolean).map(line => JSON.parse(line)).find(row => row.cleanup);
    assert.equal(result.unreleased.length, 1);
    assert.match(result.unreleased[0].name, /process and signing copy/);
  } finally { await rm(directory, { recursive: true, force: true }); }
}, 65000);
test('signing ownership follows the recorded process instead of shared directory counts', async () => {
  const root = await mkdtemp(join(tmpdir(), 'signing-ownership-')), other = join(root, 'code_sign_clone.other'), owned = join(root, 'code_sign_clone.owned');
  await mkdir(other); const before = (await readdir(root)).length;
  await mkdir(owned); const held = join(owned, 'held'); await writeFile(held, 'held');
  const child = Bun.spawn([process.execPath, '-e', `import { open } from 'node:fs/promises'; const file=await open(process.argv[1]); console.log('ready'); setInterval(()=>file,1000);`, held], { stdout: 'pipe', stderr: 'ignore' });
  try {
    await child.stdout.getReader().read();
    const evidence = await signingCopyOf(child.pid, root);
    assert.deepEqual(evidence, { status: 'still there', path: owned });
    await rm(other, { recursive: true });
    assert.equal((await readdir(root)).length, before);
    await assert.rejects(absent(evidence.path));
  } finally { child.kill('SIGKILL'); await child.exited; await rm(root, { recursive: true, force: true }); }
});
