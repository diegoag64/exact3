import { test, expect } from 'bun:test';
import { createServer } from 'node:net';
import { createServer as httpServer } from 'node:http';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { backendPreflight } from './agent-test.mjs';
import { failedTests } from '../../host/web-js/conform-steps.mjs';
import { serveBuildTree } from '../../host/web/serve.mjs';

test('an unavailable optional backend is a note and a required Snapback backend refuses with a fix', async () => {
  const dist = mkdtempSync(resolve(tmpdir(), 'exact-backend-'));
  const server = createServer().listen(0, '127.0.0.1');
  await new Promise(ok => server.once('listening', ok));
  const origin = `http://127.0.0.1:${server.address().port}`;
  await new Promise(ok => server.close(ok));
  try {
    mkdirSync(resolve(dist, '.gen'));
    writeFileSync(resolve(dist, '.gen/admission-data.js'), `export const grants = ${JSON.stringify([`net.fetch ${origin}/api`])};`);
    const notes = [];
    await backendPreflight({ manifest: {} }, dist, line => notes.push(line));
    expect(notes).toEqual([`note: no backend at ${origin} (source: built net.fetch grant): nothing listens there (a built net.fetch grant); a test that loads from it fails`]);
    await expect(backendPreflight({ manifest: { typescript: { sources: { snapback4: './client' } } } }, dist))
      .rejects.toThrow('Start the local server declared by app.json commands.server');
  } finally { rmSync(dist, { recursive: true, force: true }); }
});

test('the browser test entry reports a failing app test by name, detail and final counts', async () => {
  const root = resolve(import.meta.dir, '../..'), dir = mkdtempSync(resolve(root, 'target/browser-results-')), dist = resolve(dir, 'dist');
  let server;
  try {
    writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Results', app: { id: 'test.exact.results', name: 'Results' }, rust: false }));
    writeFileSync(resolve(dir, 'app.contract'), 'component App\n  view\n    text "hello" testId="greeting"\n');
    const file = resolve(dir, 'app.test.contract');
    writeFileSync(file, 'test "reports the wrong greeting"\n  expect text "greeting" == "wrong"\n');
    const built = spawnSync(process.execPath, ['host/web/build.mjs', 'results'], { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir, EXACT_WEB_DIST: dist }, encoding: 'utf8' });
    expect(built.status, built.stdout + built.stderr).toBe(0);
    server = httpServer((req, res) => serveBuildTree(dist, req, res));
    await new Promise(ok => server.listen(0, '127.0.0.1', ok));
    const child = Bun.spawn([process.execPath, 'tools/browser/test.mjs', 'web', '--app', 'results', '--url', `http://127.0.0.1:${server.address().port}`, '--test', file], {
      cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe',
    });
    const [stdout, stderr, status] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
    expect(status, stdout + stderr).toBe(1);
    expect(stdout, stderr).toContain('test "reports the wrong greeting": FAIL');
    expect(stdout).toContain('0 passed, 1 failed, 0 skipped');
    const failures = failedTests(stdout);
    expect(failures).toHaveLength(1);
    expect(failures[0]).toContain('reports the wrong greeting');
    expect(failures[0]).toContain('wrong');
    expect(failures[0]).toContain('hello');
  } finally {
    if (server) await new Promise(ok => server.close(ok));
    rmSync(dir, { recursive: true, force: true });
  }
}, 60000);
