import assert from 'node:assert/strict';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'bun:test';
import { acceptsReplay, expectedReplayCases, replayFailure } from '../../replay/scripts/wasm.mjs';
import { artifactPath } from '../../scripts/artifact.mjs';

test('Cargo artifact selection accepts exactly one target of the named kind', () => {
  const row = (path, name = 'drive', kind = 'example') => ({
    reason: 'compiler-artifact',
    target: { name, kind: [kind] },
    filenames: [path],
    executable: kind === 'example' && !path.endsWith('.wasm') ? path : null,
  });
  assert.equal(artifactPath([row('/tmp/other.wasm', 'other'), row('/tmp/drive.wasm')], {
    name: 'drive', kind: 'example', extension: 'wasm',
  }), '/tmp/drive.wasm');
  assert.throws(() => artifactPath([], { name: 'drive', kind: 'example', extension: 'wasm' }), /found 0/);
  assert.throws(() => artifactPath([row('/tmp/a/drive.wasm'), row('/tmp/b/drive.wasm')], {
    name: 'drive', kind: 'example', extension: 'wasm',
  }), /found 2/);
});

test('the cells architecture gate refuses an empty run and the measure gate propagates its runner', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'game cells gate '));
  const command = async (name, body) => writeFile(join(dir, name), `#!/bin/sh\n${body}`, { mode: 0o755 });
  const scripts = join(dir, 'game/trials/cells/scripts'), target = join(dir, 'target');
  const runGate = async (source, native, wasm) => {
    await writeFile(join(scripts, 'two-architectures'), source, { mode: 0o755 });
    const child = Bun.spawn(['sh', join(scripts, 'two-architectures')], {
      stdout: 'pipe', stderr: 'pipe', env: { ...process.env, PATH: `${dir}:${process.env.PATH}`, NATIVE_READING: native, WASM_READING: wasm },
    });
    return { status: await child.exited, stderr: await new Response(child.stderr).text() };
  };
  try {
    await mkdir(scripts, { recursive: true });
    await mkdir(target, { recursive: true });
    await command('cargo', 'exit 0\n');
    await command('bun', `case "$*" in
  *'--name cells_digest '*) printf '%s\\n' '${join(target, 'cells-digest')}' ;;
  *'--name cells_digest_wasm '*) printf '%s\\n' '${join(target, 'cells-digest.wasm')}' ;;
  *'--name measure '*) printf '%s\\n' '${join(target, 'measure-runner')}' ;;
  *) printf %s "$WASM_READING" ;;
esac
`);
    await command('rustc', "printf 'host: test-host\\n'\n");
    await writeFile(join(target, 'cells-digest'), '#!/bin/sh\nprintf %s "$NATIVE_READING"\n', { mode: 0o755 });
    const source = await readFile('game/trials/cells/scripts/two-architectures', 'utf8');
    const nativeGuard = "[ -n \"$native\" ] || { echo 'native digest did not run or was empty' >&2; exit 1; }\n";
    const wasmGuard = "[ -n \"$wasm\" ] || { echo 'wasm32 digest did not run or was empty' >&2; exit 1; }\n";
    const native = await runGate(source, '', 'same');
    assert(native.status !== 0 && /native digest did not run or was empty/.test(native.stderr), 'empty native reading was not refused by its guard');
    const wasm = await runGate(source, 'same', '');
    assert(wasm.status !== 0 && /wasm32 digest did not run or was empty/.test(wasm.stderr), 'empty wasm reading was not refused by its guard');
    assert.equal((await runGate(source, 'same', 'same')).status, 0, 'two successful readings did not compare');
    assert(!/native digest/.test((await runGate(source.replace(nativeGuard, ''), '', 'same')).stderr), 'seeded missing native guard was not exposed');
    assert(!/wasm32 digest/.test((await runGate(source.replace(wasmGuard, ''), 'same', '')).stderr), 'seeded missing wasm guard was not exposed');

    await command('sysctl', "printf '{ 1.0 1.0 1.0 }\\n'\n");
    const runnerLog = join(dir, 'runner.log');
    await writeFile(join(target, 'measure-runner'), '#!/bin/sh\nprintf ran > "$RUNNER_LOG"\nexit 7\n', { mode: 0o755 });
    const measure = await readFile('game/trials/cells/scripts/measure', 'utf8');
    const runMeasure = async text => {
      await writeFile(join(scripts, 'measure'), text, { mode: 0o755 });
      await rm(runnerLog, { force: true });
      const child = Bun.spawn(['sh', join(scripts, 'measure'), '1'], { stdout: 'ignore', stderr: 'ignore', env: { ...process.env, PATH: `${dir}:${process.env.PATH}`, CELLS_TARGET: target, CELLS_BUILDS: 'native-z', RUNNER_LOG: runnerLog } });
      return child.exited;
    };
    assert.equal(await runMeasure(measure), 7, 'the measure did not propagate its runner exit');
    assert.equal(await readFile(runnerLog, 'utf8'), 'ran', 'the measure did not run its reported runner');
    const suppressed = measure.replace('native-z) reading=$("$native_z" "$ticks" $only) ;;', 'native-z) reading=$("$native_z" "$ticks" $only) || : ;;');
    assert.notEqual(suppressed, measure, 'the runner-suppression seed changed no command');
    assert.equal(await runMeasure(suppressed), 0, 'seeded runner failure was not hidden');
  } finally { await rm(dir, { recursive: true, force: true }); }
});

test('seed selectors inherited from Object.prototype are refused before a run', async () => {
  for (const selector of ['toString', 'constructor']) {
    const child = Bun.spawn([process.execPath, 'game/web/tests/seeds.mjs', selector], { stdout: 'pipe', stderr: 'pipe' });
    const [status, stderr] = await Promise.all([child.exited, new Response(child.stderr).text()]);
    assert.notEqual(status, 0, `${selector} ran no seed and passed`);
    assert.match(stderr, /unknown seed selector/, `${selector} was not refused as an unknown selector`);
  }
});

test('the replay wasm gate reads one malformed count and reports how to update it', async () => {
  const expected = expectedReplayCases(await readFile('game/replay/tests/malformed.rs', 'utf8'));
  const valid = { rows: Array.from({ length: expected }, () => ({ code: 901, expected: 901 })), kept: true, limits: [10, 5, 0], start: 958 };
  assert(acceptsReplay(valid, expected));
  assert(!acceptsReplay({ ...valid, rows: [] }, expected), 'empty malformed suite passed');
  assert(!acceptsReplay({ ...valid, limits: [0, 0, 0] }, expected), 'premature budget refusals passed');
  assert.equal(replayFailure({ ...valid, rows: [...valid.rows, valid.rows[0]] }, expected), `malformed capsule case count: found ${expected + 1}, expected ${expected}; update MALFORMED_CASES in game/replay/tests/malformed.rs when adding a case`);
});
