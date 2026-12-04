# ChronoBounce authoring diary

**App:** `apps/chronobounce`
**Date:** 2026-12-04
**Topic:** Building a fresh ricochet game from scratch across migrations, foresight, rewind-carry, modal audio, Contract HUD, and incremental autosaves.

## Rough
- **Standalone workspace `[patch.crates-io]` for `taffy`:** Any standalone app workspace depending on `exact-game-ui` / `exact-kernel` must repeat `[patch.crates-io] taffy = { path = "../../vendor/taffy" }` or Cargo resolves upstream `taffy 0.14` and fails to compile `exact-kernel`.
- **Single-thread `ContractSession` role guard:** Booting two `ContractSession` instances simultaneously on the same thread panics in `kernel/src/style/roles/session.rs` ("a role resolved with no session bound while several live on this thread"). Callers running `audit_contract_matrix` must drop any earlier `ContractSession` first.
- **`exact_game_core::math` vs std `f32`:** Easy to reach for `.sin()`/`.sqrt()` out of habit; running `bun game/scripts/determinism.mjs apps/chronobounce/src` caught that immediately before even compiling.
- **`exact-game-durable` has no built-in `MemoryStore`:** Each test/app writing against `exact_game_durable::Store` defines its own 15-line `BTreeMap` in-memory store.

## Lean in
- **Declarative `MigrationChain::transform_resource` (`LLP 1183.017`):** Upgrading `ScoreV1 -> ScoreV2` took 8 lines of pure Rust with zero dependency on keeping the legacy game type linked in production.
- **Parallel foresight (`Sim::freeze` + `rollout_branches_parallel`):** Bit-identical to serial `rollout_branches` out of the box with zero `!Send` ceremony.
- **Responsive `HudMatrixAudit`:** Catching touch tap-target sizing (`min-width=44 min-height=44`) and narrow-viewport wrapping (`flex-wrap="wrap"`) hostlessly in milliseconds eliminated guesswork.

## Needed
- Optional helper in `game/dev` to boot a local `serve.mjs` + `control.mjs` session directly from a standalone `apps/<name>` workspace without requiring `game/Cargo.toml` membership.

## Checkpoints
- `apps/chronobounce`: 0 determinism violations, 0 missing HUD keys, 0 HUD matrix issues across all 5 standard viewports, full integration test green.
