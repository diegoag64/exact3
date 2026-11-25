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
const { instance } = await WebAssembly.instantiate(await Bun.file(process.argv[2]).arrayBuffer(), {});
const x = instance.exports, rows = [];
for (let i = 0; i < x.replay_cases(); i++) rows.push({ case: i, code: x.replay_case(i), expected: x.replay_case_expected(i), text: !!x.replay_case_text(i) });
const legacy = BigInt.asUintN(64, x.replay_legacy()), legacyCode = x.replay_legacy_code(), names = !!x.replay_names();
const kept = names ? legacy !== 0n && legacyCode === 0 : legacy === 0n && legacyCode === 510;
const limits = [0, 1, 2].map(i => Number(x.replay_limit(i)));
const start = x.replay_start_limit();
console.log(JSON.stringify({ cases: rows, names, legacy: '0x' + legacy.toString(16).padStart(16, '0'), legacyCode, limits, start }));
process.exit(rows.every(r => r.code === r.expected) && kept && limits.every(end => end >= 0) && start === 958 ? 0 : 1);
