import assert from 'node:assert/strict';
import { Owner } from '../../scripts/check-owner.mjs';
import { expect, test } from 'bun:test';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { selectGame } from '../../web/pages.mjs';
import { confirmedSeed, runSeed, seedReasons } from './join-seeds.mjs';
import { sameCanvas } from './join-delivery.mjs';

test('a picture mismatch names both pictures, the browser and the adapter', () => {
  const rendering = () => 'Chromium test, adapter test-device';
  sameCanvas(Buffer.from([1]), Buffer.from([1]), 'put back versus opening', rendering);
  expect(() => sameCanvas(Buffer.from([2]), Buffer.from([1]), 'put back versus opening', rendering))
    .toThrow('put back versus opening; Chromium test, adapter test-device');
});

test('a timeout or an unrelated exit never proves a browser seed', () => {
  expect(confirmedSeed('table-bake', new Error('Timeout waiting for navigation'), true)).toBe(false);
  for (const [seed, reason] of Object.entries(seedReasons)) {
    expect(confirmedSeed(seed, new Error(reason), true)).toBe(false);
    expect(confirmedSeed(seed, { code: 'ERR_ASSERTION', message: reason }, false)).toBe(false);
  }
});

test('the serving and comparison builds select the supplied copy of the look directory', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'tune-build-'));
  try {
    const game = await selectGame(['--game', 'plant-life', '--looks', dir]);
    expect(resolve(game.dir, game.looks)).toBe(dir);
  } finally { await rm(dir, { recursive: true, force: true }); }
});

test('killing a meeting writer leaves the tracked look file byte for byte', async () => {
  const file = 'game/fixtures/plant-life/looks/picture.scene', before = await readFile(file);
  const root = await mkdtemp(join(tmpdir(), 'tune-killed-'));
  const child = Bun.spawn([process.execPath, '-e', `
    import { copiedLooks } from './game/dev/tests/join-delivery.mjs';
    import { writeFile } from 'node:fs/promises';
    const copy = await copiedLooks(${JSON.stringify(root)});
    await writeFile(copy.file, copy.original.replace('sun_strength: 3.4', 'sun_strength: 7'));
    console.log('saved-copy');
    setInterval(() => {}, 1000);
  `], { stdout: 'pipe', stderr: 'pipe' });
  const timer = setTimeout(() => child.kill('SIGKILL'), 60_000);
  try {
    const reader = child.stdout.getReader();
    const { value } = await reader.read();
    expect(new TextDecoder().decode(value)).toContain('saved-copy');
    child.kill('SIGKILL');
    await child.exited;
    expect(await readFile(file)).toEqual(before);
  } finally {
    clearTimeout(timer);
    child.kill('SIGKILL');
    await child.exited;
    await rm(root, { recursive: true, force: true });
  }
});


test('an expected seed assertion cannot erase a release deadline followed by successful force', async () => {
  for (const missesDeadline of [false, true]) {
    let forced = 0;
    const owner = new Owner({
      clock: { set(callback, limit) { if (missesDeadline && limit === 2) queueMicrotask(callback); }, clear() {} },
      limits: { acquire: 1, release: 2, force: 3 },
    });
    const result = await runSeed(owner, async () => {
      await owner.acquire({ name: 'browser', begin: () => ({}),
        release: () => missesDeadline ? new Promise(() => {}) : undefined,
        force: () => { forced += 1; },
      }).ready;
      assert.fail(seedReasons['without-present']);
    }, 'without-present', () => true);
    expect(result.status).toBe(missesDeadline ? 1 : 0);
    expect(result.unreleased).toEqual([]);
    expect(forced).toBe(missesDeadline ? 1 : 0);
    if (missesDeadline) {
      expect(result.error.message).toContain('browser: release deadline');
      expect(result.cleanup).toEqual([{ name: 'browser', release: 'never', forced: true }]);
    } else expect(result.error).toBeUndefined();
  }
});
