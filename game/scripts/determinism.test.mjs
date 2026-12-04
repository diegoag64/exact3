import { expect, test } from 'bun:test';
import { resolve } from 'node:path';
import { scanPaths, scanSource } from './determinism.mjs';

test('clean deterministic simulation code passes with zero violations', () => {
  const clean = `
    use std::collections::BTreeMap;
    use exact_game_core::math::sin_cos;

    pub fn step(angle: f32) -> (f32, f32) {
      let _map: BTreeMap<u32, f32> = BTreeMap::new();
      sin_cos(angle)
    }

    #[cfg(test)]
    mod tests {
      use std::collections::HashMap;
      #[test]
      fn test_only_code_is_allowed() {
        let _ = 1.0_f32.sin();
        let _m: HashMap<u32, u32> = HashMap::new();
      }
    }
  `;
  expect(scanSource(clean, 'sim.rs')).toEqual([]);
});

test('flags transcendentals, HashMap, wall clocks, thread_rng, and thread_local with exact line numbers', () => {
  const bad = [
    'pub fn tick(x: f32) -> f32 {',
    '  let a = x.sin();',
    '  let b = x.powf(2.0);',
    '  let _m: HashMap<u32, u32> = HashMap::new();',
    '  let _t = SystemTime::now();',
    '  let _r = rand::thread_rng();',
    '  let _ok = x.cos(); // exact:nondet-ok',
    '  a + b',
    '}',
    'thread_local! { static BAD: u32 = 0; }',
  ].join('\n');
  const found = scanSource(bad, 'bad.rs');
  expect(found.map(v => [v.line, v.rule])).toEqual([
    [2, 'nondet-transcendental'],
    [3, 'nondet-transcendental'],
    [4, 'nondet-hash-collection'],
    [5, 'nondet-wall-clock'],
    [6, 'nondet-rng'],
    [10, 'nondet-thread-local'],
  ]);
  for (const v of found) expect(v.fix.length).toBeGreaterThan(10);
});

test('real in-tree game fixture (cairn) passes static determinism check', async () => {
  const cairnSrc = resolve(import.meta.dir, '../fixtures/cairn/src');
  const res = await scanPaths([cairnSrc]);
  expect(res.filesScanned).toBeGreaterThan(0);
  expect(res.violations).toEqual([]);
  expect(res.ok).toBe(true);
});
