// Tests for staged whole-instance reload with determinism & replay gates (LLP 1183.009 O6-O10, LLP 1183.015 Rank #1).
import { afterAll, expect, test } from 'bun:test';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { stageReload } from '../reload.mjs';

const dirs = [];
afterAll(async () => {
  await Promise.all(dirs.map(d => rm(d, { recursive: true, force: true })));
});

async function workspace() {
  const root = await mkdtemp(join(tmpdir(), 'exact-reload-'));
  dirs.push(root);
  const activePath = join(root, 'active.wasm');
  const stageDir = join(root, 'stage');
  await writeFile(activePath, 'v1-active-bytes');
  return { root, activePath, stageDir };
}

test('clean build + passing replay atomically swaps staged candidate into active path', async () => {
  const { activePath, stageDir } = await workspace();
  const res = await stageReload({
    activePath,
    stageDir,
    build: async staged => {
      await writeFile(staged, 'v2-candidate-bytes');
      return { ok: true };
    },
    verifyReplay: async staged => {
      const bytes = await readFile(staged, 'utf8');
      return {
        ok: bytes === 'v2-candidate-bytes',
        firstDifferenceTick: null,
        baselineHash: '0x1111',
        candidateHash: '0x1111',
      };
    },
  });
  expect(res.ok).toBe(true);
  expect(res.swapped).toBe(true);
  expect(await readFile(activePath, 'utf8')).toBe('v2-candidate-bytes');
});

test('compile error preserves active artifact untouched and returns build failure', async () => {
  const { activePath, stageDir } = await workspace();
  const res = await stageReload({
    activePath,
    stageDir,
    build: async () => ({ ok: false, message: 'rustc: error[E0308]: mismatched types' }),
  });
  expect(res.ok).toBe(false);
  expect(res.swapped).toBe(false);
  expect(res.stage).toBe('build');
  expect(res.message).toContain('E0308');
  expect(await readFile(activePath, 'utf8')).toBe('v1-active-bytes');
});

test('retroactive replay divergence refuses swap and keeps active artifact intact', async () => {
  const { activePath, stageDir } = await workspace();
  const res = await stageReload({
    activePath,
    stageDir,
    build: async staged => {
      await writeFile(staged, 'v2-divergent');
      return { ok: true };
    },
    verifyReplay: async () => ({
      ok: false,
      firstDifferenceTick: 18,
      baselineHash: '0xaaaa',
      candidateHash: '0xbbbb',
      message: 'retroactive replay diverged at tick 18',
    }),
  });
  expect(res.ok).toBe(false);
  expect(res.swapped).toBe(false);
  expect(res.stage).toBe('replay');
  expect(res.replay.firstDifferenceTick).toBe(18);
  expect(await readFile(activePath, 'utf8')).toBe('v1-active-bytes');
});

test('static determinism violation blocks reload before build starts', async () => {
  const { root, activePath, stageDir } = await workspace();
  const badRs = join(root, 'bad.rs');
  await writeFile(badRs, 'pub fn step(a: f32) -> f32 { a.sin() }\n');
  let built = false;
  const res = await stageReload({
    activePath,
    stageDir,
    determinismPaths: [badRs],
    build: async staged => {
      built = true;
      await writeFile(staged, 'should-not-run');
      return { ok: true };
    },
  });
  expect(res.ok).toBe(false);
  expect(res.stage).toBe('determinism');
  expect(built).toBe(false);
  expect(res.violations.length).toBe(1);
  expect(await readFile(activePath, 'utf8')).toBe('v1-active-bytes');
});
