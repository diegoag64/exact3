// Reads the replay's wasm example (`examples/replay_wasm.rs`, built for wasm32-unknown-unknown)
// and prints each malformed capsule's code beside the code that should refuse it, the kept
// capsule's replay hash, the last tick each recording carried across the byte limit accepted,
// and the code that refuses a starting save over it. Exits nonzero where a code differs, the
// kept capsule is refused or a recording does not round-trip; a panic traps, and fails the run.
// A release build is a delivery, which carries no declared names: it refuses the text form
// (E0938), and refuses the kept capsule, written before inputs carried fingerprints, with
// E0510, since it holds no names to compare it by.
//
//     cargo build [--release] --manifest-path game/Cargo.toml -p exact-game-replay --example replay_wasm --target wasm32-unknown-unknown
//     bun game/replay/scripts/wasm.mjs game/target/wasm32-unknown-unknown/<debug|release>/examples/replay_wasm.wasm
import { readFile } from 'node:fs/promises';
const COUNT_SOURCE = 'game/replay/tests/malformed.rs';
export function expectedReplayCases(source) {
  const found = source.match(/const MALFORMED_CASES: usize = (\d+);/);
  if (!found) throw Error(`no MALFORMED_CASES in ${COUNT_SOURCE}; fix: restore its one stated malformed-case count`);
  return Number(found[1]);
}
export const replayFailure = ({ rows, kept, limits, start }, expected) => rows.length !== expected
  ? `malformed capsule case count: found ${rows.length}, expected ${expected}; update MALFORMED_CASES in ${COUNT_SOURCE} when adding a case`
  : !rows.every(r => r.code === r.expected) ? 'a malformed capsule returned the wrong refusal code'
  : !kept ? 'the kept or legacy capsule had the wrong outcome'
  : JSON.stringify(limits) !== '[10,5,0]' ? `recording limits were ${JSON.stringify(limits)}, expected [10,5,0]`
  : start !== 958 ? `the starting-save limit was ${start}, expected 958` : '';
export const acceptsReplay = (result, expected) => !replayFailure(result, expected);
if (import.meta.main) {
  const { instance } = await WebAssembly.instantiate(await Bun.file(process.argv[2]).arrayBuffer(), {});
  const x = instance.exports, rows = [];
  for (let i = 0; i < x.replay_cases(); i++) rows.push({ case: i, code: x.replay_case(i), expected: x.replay_case_expected(i), text: !!x.replay_case_text(i) });
  const legacy = BigInt.asUintN(64, x.replay_legacy()), legacyCode = x.replay_legacy_code(), names = !!x.replay_names();
  const kept = names ? legacy !== 0n && legacyCode === 0 : legacy === 0n && legacyCode === 510;
  const limits = [0, 1, 2].map(i => Number(x.replay_limit(i)));
  const start = x.replay_start_limit();
  console.log(JSON.stringify({ cases: rows, names, legacy: '0x' + legacy.toString(16).padStart(16, '0'), legacyCode, limits, start }));
  const expected = expectedReplayCases(await readFile(COUNT_SOURCE, 'utf8'));
  const failure = replayFailure({ rows, kept, limits, start }, expected);
  if (failure) console.error(failure);
  process.exit(failure ? 1 : 0);
}
