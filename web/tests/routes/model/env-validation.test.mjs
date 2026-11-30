import { expect, test } from 'bun:test';
import { resolve } from 'node:path';

const repo = resolve(import.meta.dirname, '../../../..');

function runScript(args, env) {
  const proc = Bun.spawnSync(['bun', ...args], {
    cwd: repo,
    env: { ...process.env, ...env },
    stdout: 'pipe',
    stderr: 'pipe',
  });
  return {
    code: proc.exitCode,
    stderr: proc.stderr.toString(),
  };
}

const INVALID = ['', '   ', 'abc', '0', '-1', '1.5'];

test('model runners refuse empty, non-numeric, zero, negative, and fractional env overrides', () => {
  const cases = [
    ['EXACT_ROUTE_MODEL_LENGTH', ['web/tests/routes/model/check.mjs', '--blocking']],
    ['EXACT_ROUTE_MODEL_LENGTH', ['web/tests/routes/model/emitted.mjs', '--compare', '/nonexistent']],
    ['EXACT_CONTROL_MODEL_WALKS', ['web/tests/controls/model/check.mjs']],
    ['EXACT_CONTROL_WALKS', ['web/tests/controls/model/emitted.mjs']],
    ['EXACT_ROUTE_MODEL_LENGTH', ['-e', "import { delivery } from './web/tests/routes/model/delivery.mjs'; await delivery(() => {});"]],
  ];
  for (const [variable, args] of cases) {
    for (const value of INVALID) {
      const result = runScript(args, { [variable]: value });
      expect(result.code, `${variable}=${JSON.stringify(value)} (${args[0]})`).not.toBe(0);
      expect(result.stderr, `${variable}=${JSON.stringify(value)} (${args[0]})`).toContain('RangeError');
    }
  }
  const lowCount = runScript(
    ['-e', "import { delivery } from './web/tests/routes/model/delivery.mjs'; await delivery(() => {});"],
    { EXACT_ROUTE_DELIVERY_COUNT: '' },
  );
  expect(lowCount.code).not.toBe(0);
  expect(lowCount.stderr).toContain('RangeError');
});
