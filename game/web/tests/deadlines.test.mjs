import assert from 'node:assert/strict';
import { access } from 'node:fs/promises';

// The parent deadline also refuses a check whose own timer or cleanup is broken.
for (const seed of ['never-settles', 'page-never-settles', 'close-never-settles', 'launch-never-settles']) {
  const started = performance.now();
  const child = Bun.spawn(['bun', 'game/web/check.mjs', '--seed', seed], { stdout: 'pipe', stderr: 'pipe' });
  const watchdog = setTimeout(() => child.kill('SIGKILL'), 15000);
  const [status, out, err] = await Promise.all([child.exited, new Response(child.stdout).text(), new Response(child.stderr).text()]);
  clearTimeout(watchdog);
  assert.equal(status, 1, `${seed}: exits non-zero before the parent watchdog`);
  assert.match(err, new RegExp(`deadline.*${seed}|${seed}.*deadline`), `${seed}: names the step that missed its deadline`);
  assert.match(out, /"cleanup":"PASS"/, `${seed}: releases its browser, server and directory`);
  const events = err.split('\n').filter(line => line.startsWith('{')).map(line => JSON.parse(line));
  for (const { pid } of events.filter(row => row.pid)) assert.throws(() => process.kill(pid, 0), error => error.code === 'ESRCH', `${seed}: browser exited`);
  const server = events.find(row => row.step === 'server');
  await assert.rejects(fetch(`http://127.0.0.1:${server.port}`, { signal: AbortSignal.timeout(1000) }), `${seed}: server stopped`);
  await assert.rejects(access(`game/web/dist/${server.directory}`), `${seed}: run directory removed`);
  console.log(JSON.stringify({ seed, status: 'REFUSED', milliseconds: Math.round(performance.now() - started) }));
}
