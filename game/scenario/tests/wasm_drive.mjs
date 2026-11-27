import { assertBunVersion } from '../../web/bun-pin.mjs';
assertBunVersion();
// Runs `drive_exports!` as wasm32 (the `scenario_drive_wasm` example) under Bun: a
// thousand drives and a thousand refused drives in one instance leave its memory the
// size the first pair left it, and a length the instance cannot hold is refused through
// the run, not trapped.
// --seeds mutates the exports' source out of band (the release left out, the unchecked
// allocation), requires the same check to refuse each, and restores the source.
//
// Usage: bun game/scenario/tests/wasm_drive.mjs [--seeds]
import { readFileSync, writeFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import assert from 'node:assert/strict';

const root = resolve(import.meta.dir, '../../..');
const wasm = resolve(root, 'game/target/wasm32-unknown-unknown/debug/examples/scenario_drive_wasm.wasm');
const DRIVES = 1000;

function build() {
  const result = spawnSync('cargo', ['build', '--manifest-path', 'game/Cargo.toml', '-p',
    'exact-game-scenario', '--example', 'scenario_drive_wasm', '--target', 'wasm32-unknown-unknown'], {
    cwd: root, stdio: 'inherit', env: { ...process.env, CARGO_BUILD_JOBS: '4',
      CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0' },
  });
  assert.equal(result.status, 0, 'the drive fixture builds');
}

async function check() {
  const { instance } = await WebAssembly.instantiate(readFileSync(wasm), {});
  const e = instance.exports;
  const bytes = Uint8Array.from({ length: e.scenario_drive_len() }, (_, at) => e.scenario_drive_byte(at));
  // One drive through the exports: the pins, or the refusal's text. The buffer is
  // released either way, as `game/scripts/architectures.mjs` releases it.
  const drive = (input) => {
    const b = e.exact_scenario_drive_buffer(input.length);
    try {
      const at = e.exact_scenario_drive_input(b) >>> 0;
      if (at !== 0) new Uint8Array(e.memory.buffer, at, input.length).set(input);
      const n = e.exact_scenario_drive_run(b) >>> 0;
      if (n === 0xffff_ffff) {
        const text = new Uint8Array(e.memory.buffer, e.exact_scenario_drive_refusal(b) >>> 0, e.exact_scenario_drive_refusal_len(b));
        return { at, refusal: new TextDecoder().decode(text) };
      }
      return { at, pins: Array.from(new BigUint64Array(e.memory.buffer, e.exact_scenario_drive_pins(b) >>> 0, 3 * n)) };
    } finally {
      e.exact_scenario_drive_release(b);
    }
  };
  const pair = () => [drive(bytes), drive(bytes.subarray(0, bytes.length - 1))];
  const [ran, refused] = pair();
  assert.equal(ran.pins?.length, 6, `the drive gives two pins: ${JSON.stringify(ran.refusal)}`);
  assert(refused.refusal, 'a drive cut short is refused');
  const first = e.memory.buffer.byteLength;
  for (let i = 1; i < DRIVES; i++) {
    const [again, cut] = pair();
    assert.deepEqual(again.pins, ran.pins, `drive ${i} gave other pins`);
    assert.equal(cut.refusal, refused.refusal, `refused drive ${i} gave another refusal`);
  }
  const last = e.memory.buffer.byteLength;
  assert.equal(last, first, `memory grew from ${first} to ${last} bytes over ${DRIVES} pairs of drives`);
  const oversized = drive({ length: 0xffff_ffff });
  assert.equal(oversized.at, 0, 'a length the instance cannot hold was given an input');
  assert.match(oversized.refusal ?? '', /cannot be allocated/, 'a length the instance cannot hold is refused with its reason');
  assert.deepEqual(drive(bytes).pins, ran.pins, 'the instance drives after a refused length');
  return { first, last };
}

build();
const { first, last } = await check();
console.log(`PASS wasm32 ${DRIVES} drives and ${DRIVES} refused in one instance: memory ${first} bytes after the first pair, ${last} after the last; a ${0xffff_ffff}-byte drive refused`);

if (process.argv.includes('--seeds')) {
  const path = resolve(root, 'game/scenario/src/wasm.rs');
  const cases = [
    ['the release left out', /memory grew/, [['            drop(b);', '            std::mem::forget(b);']]],
    ['the unchecked allocation', /unreachable|RuntimeError/i, [[
      '        let mut input = Vec::new();\n        let held = usize::try_from(len).is_ok_and(|len| input.try_reserve_exact(len).is_ok());',
      '        let mut input = vec![0; len as usize];\n        let held = true;',
    ]]],
  ];
  const original = readFileSync(path, 'utf8');
  try {
    for (const [name, expected, edits] of cases) {
      let changed = original;
      for (const [before, after] of edits) {
        assert.equal(changed.split(before).length, 2, `one seed site: ${before}`);
        changed = changed.replace(before, after);
      }
      writeFileSync(path, changed);
      build();
      let refusal = null;
      try { await check(); } catch (error) { refusal = error; }
      assert(refusal, `seed ${name} was accepted`);
      assert.match(`${refusal.name}: ${refusal.message}`, expected, `seed ${name} was refused for another reason: ${refusal.message}`);
      console.log(`PASS seed ${name} refused: ${refusal.name}: ${refusal.message.split('\n')[0]}`);
      writeFileSync(path, original);
    }
  } finally {
    writeFileSync(path, original);
  }
}
