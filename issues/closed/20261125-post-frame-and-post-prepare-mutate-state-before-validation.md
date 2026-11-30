# post::frame and post::prepare mutate state before validation, causing raw unwrap panics, dropped post schedules, and leaked GPU targets on refusal

**Status:** Closed
**Systems:** render-core, post
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Validate phase and seat before taking `seat.schedule`, restore the schedule across unwinds in `post::frame`, and defer `post::prepare` until after `Renderer::plan` succeeds.
**Severity:** P2
**Related:** LLP 1184 (Mid-flight cancellation and teardown)

Verification: verified by running.

At `9166f412`, two post-processing hooks mutate renderer/GPU state before frame validation runs:

1. **Raw `Option::unwrap()` panic on unsynced or forgotten views (`game/render-core/src/post.rs:63-80`):** `Renderer::frame` (`game/render-core/src/frame.rs:410-416`) dispatches directly to `post::frame`, which executes `let schedule = std::mem::take(&mut renderer.seats.get_mut(ViewKey(id)).unwrap().schedule);` at `post.rs:71` before `frame_scheduled` checks `phase` or calls `self.seat(sim, view)`. Calling `frame` on a view that was never synced or was forgotten panics with a raw `Option::unwrap()` failure instead of the typed `E0256`/`E0255` refusal (`game/render-core/src/refusal.rs:108-109`).
2. **Dropped post schedule after any `frame_scheduled` refusal (`game/render-core/src/post.rs:71-79`, `game/post/src/lib.rs:658-679`):** Because `post::frame` takes `seat.schedule` out of `renderer.seats` before calling `renderer.frame_scheduled(...)` and only restores it on line `78`, any refusal unwind inside `frame_scheduled` (invalid `phase`, unsynced `sim`/`view`, missing camera, zero-sized view, pixel-fit refusal, or draw refusal) leaves `seat.schedule` permanently empty (`Vec::new()`). Because `Post`'s `ViewState.scheduled` still caches the prior `(active.len(), pixels, reversed, skipped)` tuple (`game/post/src/lib.rs:667-670`), `Post::schedule` returns `None` on subsequent ticks (`post.rs:51-60`) and never repopulates `seat.schedule`, silently dropping all post effects for that view.
3. **Premature GPU target release before `plan()` (`game/render-core/src/frame.rs:442-454`, `game/render-core/src/post.rs:82-92`, `game/render-core/src/gpu.rs:964-1012`):** `Renderer::frame_scheduled` invokes `(hooks.prepare)(self, &mut w, id, passes)` at `frame.rs:442-444` **before** `self.plan(passes, &scopes)` at `frame.rs:454` (even ahead of the seeded `RenderFault::PrepareBeforeCheck` fault at `445-452`). `post::prepare` drains `renderer.retired_post_views` via `std::mem::take` (`post.rs:83`) and calls `renderer.gpu.release_named(writer, retired)` (`gpu.rs:964-1012`), removing those views' targets from `self.gpu.named` and bind groups from `made.inputs`, incrementing `named_targets_released`, and writing `Command::Destroy` into the local `Writer w`. If `self.plan` refuses the schedule or a producer batch, `w` is dropped on unwind and those `Command::Destroy` commands never reach the device, permanently leaking the retired GPU textures, texture views, depth attachments, and bind groups.

**Trigger:** With `Post` registered on a `Renderer`:
- (a) Call `renderer.frame(&sim, &view, 1.0, target)` on an unsynced or forgotten `View`.
- (b) Sync a `View` with an active post effect, trigger any refusal in `renderer.frame` (such as `phase = 1.5`), recover, and call `renderer.frame` / `renderer.report` / `renderer.advance`.
- (c) Render a `View` with post effects, call `renderer.forget(view.id())`, then call `renderer.frame_scheduled` on another view with a schedule or batch that `plan()` refuses, followed by a valid `renderer.frame`.

**Actual vs. expected:**
- **Actual:** (a) Panics with `called Option::unwrap() on a None value` at `post.rs:71`. (b) `seat.schedule` becomes empty and post passes drop from `3` to `1` across subsequent frames and ticks. (c) `named_targets_released` increments from `0` to `2` during the refused call and the subsequent valid frame emits `0` `Command::Destroy` commands for the retired resources.
- **Expected:** Per `Renderer::frame` and `Renderer::frame_scheduled` doc contracts (`game/render-core/src/frame.rs:407-425`: typed refusals on unsynced sims/views and "Refusal preserves pending uploads and device resources"), `game/render-core/tests/round3.rs`, and `rules/RULES.md` P13 ("Nothing is committed before the step that can refuse it"): (a) raises `E0255`/`E0256`; (b) preserves `seat.schedule` on refusal; (c) defers `post::prepare` until after `self.plan(passes, &scopes)` succeeds so counters and device resources are untouched on refusal.

**Verification and siblings:**
- **Verified by running** a standalone probe exercising all three paths:
  - (a) Both unsynced `ViewId(99)` and forgotten `ViewId(0)` panicked at `game/render-core/src/post.rs:71:76` with `called Option::unwrap() on a None value`, whereas `renderer.report(&sim, &unsynced, 1.0)` raised the typed refusal `"the renderer has not read view 99..."`.
  - (b) After `renderer.frame(&sim, &v, 1.5, target(0))` refused with the phase diagnostic, `report.totals.passes` dropped from `3` to `1`, the next valid `frame` contained only `1` `BeginRenderPass`, and advancing another tick left `passes` stuck at `1`.
  - (c) After forgetting `ViewId(0)` and triggering a refused `frame_scheduled` (`reads(&["missing"])`) on `ViewId(1)`, `counters().named_targets_released` jumped from `0` to `2` during the refusal and the next valid `frame` emitted `0` `Command::Destroy` commands for textures, texture views, or bind groups.
- **Siblings checked:** `Renderer::frame` without `Post` (`frame.rs:414`), `Renderer::report` (`frame.rs:727-734`), and `Renderer::wants_frame` (`frame.rs:708-718`) all validate `self.seat(sim, view)` first without mutating `seat.schedule`. `self.gpu.prepare` (`frame.rs:467-472`), `self.gpu.layer_write` (`frame.rs:473-475`), and `pixel.prepare_frame` (`frame.rs:476-478`) all run after `self.plan(passes, &scopes)`, so only `post::prepare` violates pre-plan immutability.

**Suggested fix and regression test:**
- In `post::frame`, validate `phase` and `self.seat(sim, view)` first (matching `frame_scheduled` and `report`), and avoid leaving `seat.schedule` empty on unwind (either pass a small cloned `Vec<ScheduledPass>` or resolve the seat's schedule internally without `mem::take`-without-guard).
- In `Renderer::frame_scheduled` (`game/render-core/src/frame.rs:442-467`), move `if let Some((_, hooks)) = self.post { (hooks.prepare)(self, &mut w, id, passes); }` to right after `self.plan(passes, &scopes)` (immediately before `self.gpu.prepare`).
- Add regression tests in `game/render-core/tests/round3.rs` or `game/post/tests/pictures.rs` covering all three cases with `Post` registered: unsynced/forgotten view refusal code (`E0256`), post schedule survival across a refused `frame` call, and retired named targets still emitting `Command::Destroy` on the next valid frame after a refused `frame_scheduled`.

### Siblings checked

Checked Renderer::frame without Post (frame.rs:414), Renderer::report (frame.rs:727-734), Renderer::wants_frame (frame.rs:708-718), self.gpu.prepare (frame.rs:467-472), self.gpu.layer_write (frame.rs:473-475), and pixel.prepare_frame (frame.rs:476-478). All validate before mutating and prepare after plan(); only post::frame and post::prepare violate this.
