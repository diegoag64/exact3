import { runTests } from './agent-test.mjs';
const args = process.argv.slice(2);
const value = flag => {
  const i = args.indexOf(flag);
  if (i < 0) return undefined;
  if (!args[i + 1] || args[i + 1].startsWith('--')) throw new Error(`${flag} needs a value`);
  return args[i + 1];
};
if (args[0] !== 'web') throw new Error('browser tests require web as the first argument');
const file = value('--test');
if (!file) throw new Error('browser tests need --test <file>');
const result = await runTests({ host: 'web', browser: value('--browser'), app: value('--app'), url: value('--url'), file,
  atResult(result) {
    console.log(`test ${JSON.stringify(result.name)}: ${result.skipped ? 'SKIP' : result.failures.length ? 'FAIL' : 'PASS'}`);
    for (const detail of result.failures) console.log(`  ${detail}`);
    for (const note of result.notes ?? []) console.log(`  note: ${note}`);
  },
});
console.log(`${result.passed} passed, ${result.failed} failed, ${result.skipped} skipped`);
process.exit(result.failed ? 1 : 0);
