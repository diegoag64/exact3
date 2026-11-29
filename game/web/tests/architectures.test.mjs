import assert from 'node:assert/strict';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { test } from 'bun:test';

test('architecture comparisons require both wasm legs and refuse either changed digest', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'game-architecture-legs-'));
  const driver = resolve('game/scripts/architectures');
  const script = async (name, text) => writeFile(join(dir, name), '#!/bin/sh\n' + text, { mode: 0o755 });
  try {
    await script('cargo', 'case "$*" in *"run "*" -- run "*) echo "0 0x1234 0x5678";; esac\n');
    await script('uname', 'echo x86_64\n');
    await script('bun', `case "$1" in
      */artifact.mjs) printf '%s\n' "$MODULE"; exit 0;;
      */optimizer.mjs) echo optimized >> "$TRACE"; exit 0;;
    esac
    case "$*" in *optimized.wasm*) leg=optimized;; *) leg=compiler;; esac
    echo "$leg" >> "$TRACE"
    if [ "$FAULT" = "$leg" ]; then echo "0 0x9999 0x5678"; else echo "0 0x1234 0x5678"; fi
    `);
    const accept = async fault => {
      const trace = join(dir, 'trace');
      const module = join(dir, 'module.wasm');
      await writeFile(trace, '');
      await writeFile(module, 'module');
      const child = Bun.spawn(['sh', driver, 'fixture', 'drive'], {
        stdout: 'pipe', stderr: 'pipe', env: { ...process.env, PATH: `${dir}:${process.env.PATH}`, TRACE: trace, FAULT: fault, MODULE: module },
      });
      const [out, err, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
      return { code, text: out + err, legs: (await readFile(trace, 'utf8')).trim().split('\n') };
    };
    const good = await accept('');
    assert.equal(good.code, 0, good.text);
    assert(good.legs.includes('compiler') && good.legs.includes('optimized'), 'missing optimized comparison');
    for (const fault of ['compiler', 'optimized']) {
      const bad = await accept(fault);
      assert.notEqual(bad.code, 0, `${fault} mutation was accepted`);
      assert.match(bad.text, /hashes first differ/);
    }
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test('the architecture status self-check refuses helpers changed to accept everything', async () => {
  const original = await readFile('game/scripts/architectures', 'utf8');
  const run = async source => {
    const dir = await mkdtemp(join(tmpdir(), 'game-architecture-status-'));
    const script = join(dir, 'architectures');
    try {
      await writeFile(script, source, { mode: 0o755 });
      return await Bun.spawn(['sh', script, '--status-test'], { stdout: 'pipe', stderr: 'pipe' }).exited;
    } finally { await rm(dir, { recursive: true, force: true }); }
  };
  assert.equal(await run(original), 0);
  for (const helper of ['status_valid', 'x86_ran']) {
    const seeded = original.replace(new RegExp(`${helper}\\(\\) \\{[\\s\\S]*?\\n\\}`), `${helper}() { return 0;\n}`);
    assert.notEqual(seeded, original, `${helper} seed changes the helper`);
    assert.notEqual(await run(seeded), 0, `${helper} accepting everything passed its self-check`);
  }
});

test('the development architecture digest retains its unsigned high bit', async () => {
  const source = await readFile('game/fixtures/plant-life/scripts/three-architectures', 'utf8');
  const expression = source.match(/console\.log\(("0x"\+.*?)\);'/)[1];
  const check = text => assert.equal(new Function('e', `return ${text}`)({ session_new: () => 1, development_hash: () => -1n }), '0xffffffffffffffff');
  check(expression);
  const signed = expression.replace('BigInt.asUintN(64, ', '(');
  assert.notEqual(signed, expression);
  assert.throws(() => check(signed), /strictly equal/);
});
