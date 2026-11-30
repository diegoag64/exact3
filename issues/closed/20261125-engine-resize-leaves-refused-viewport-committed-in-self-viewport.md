# Engine::resize leaves refused viewport committed in self.viewport when layout fails, poisoning subsequent publications

**Status:** Closed
**Systems:** exact-engine-interim (Engine::resize / Drawing::resize)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Restored the prior `self.viewport` when layout fails in `Engine::resize` and `Shell::resized` and rolled back `runner.set_viewport` if `set_root_font_size` fails in `Interim::layout_input`.
**Severity:** P2
**Related:** LLP 1184 (Two sources of truth)

Verification: verified by running.

At `9166f412`, `Engine::resize` in the `engine!` macro (`engine/interim/src/lib.rs:924-932`, implementing `Engine` for `Interim`, `Calling<S>`, `Interim<CapturedInputs<CLOCK, SHOWN>>`, and `Selected<INPUTS>`, and delegated to by `Drawing::resize` at `engine/interim/src/drawing.rs:734-741`) overwrites `self.viewport = viewport;` at `engine/interim/src/lib.rs:929` before calling `self.layout()` at `:930`, with no rollback when `self.layout()` returns `Err`. Inside `layout_input()` (`engine/interim/src/host.rs:9-17`), `runner.set_viewport(...)` rolls back `runner.viewport` on error (`runner/src/runner/facts.rs:25-27`), but `Engine::resize` leaves `self.viewport` permanently mutated to the refused viewport while returning `Verdict::AppRefused`. (In addition, `layout_input()` runs `runner.set_viewport` and `runner.set_root_font_size` sequentially at `engine/interim/src/host.rs:13-17` without restoring `runner.viewport` if `set_root_font_size` fails.)

Note on the candidate's second claim: `Interim::stage_viewport` (`engine/interim/src/viewport.rs:49-77`, called by `InsetViewport::resize_with_insets`) does **not** leak refused safe-area insets into `kernel.env`. It defers `self.viewport = viewport;` until `:70` (after `runner.set_viewport` succeeds), and `Runner::replace_viewport` (`runner/src/runner/viewport.rs:108-136`) unconditionally restores `kernel.env` via `previous.restore(&mut self.kernel)` (`runner/src/viewport.rs:768-773`) when `runner.set_viewport` returns `Err`.

**Reachable trigger:**
Through `Engine::resize` (called from `Session::resize` in `apple/src/lib.rs:113-126`, `apple/src/captured_session.rs:95-108`, `engine/worker/src/lib.rs:281`, or directly on `Interim` / `Calling` / `Drawing`):
1. Open an app declaring `resource viewport = exactViewport() as shape Window` with a view expression that traps at a specific width, e.g., `for i in range(viewport.width == 500 ? -1 : 1) key=i`, and acknowledge the initial revision at `390x844`.
2. Call `engine.resize(Viewport { width: 500., ..DEFAULT_VIEWPORT })`.
3. Call `engine.take_revision()` (or `take_canvas_revision()` on `Drawing`), press a valid button and call `take_revision()`, or call `resize_with_insets` with the same refused viewport.

**Actual vs. expected:**
- **Actual:** `engine.resize(...)` returns `Verdict::AppRefused`, while `self.viewport` stays mutated to `width = 500.0`. Every subsequent `take_revision()` (and `take_canvas_revision()`, and scroll layout via `scroll_layout_input` at `engine/interim/src/host.rs:87-117`) re-invokes `runner.set_viewport(500.0, ...)` and fails with `Err("Instance(Trap(RangeCount ...))")`, even after unrelated valid actions succeed. A follow-up `resize_with_insets` with that refused viewport returns `Verdict::Idle` (`engine/interim/src/viewport.rs:121`).
- **Expected:** A refused `Engine::resize` restores `self.viewport` to its previous committed value so the session stays intact and subsequent `take_revision()` / `take_canvas_revision()` calls succeed against the prior viewport. Established by `rules/RULES.md` P13 ("Nothing is committed before the step that can refuse it") and `engine/api/src/lib.rs:332-334`.

**Verification and sibling sweep:**
Verified by running a standalone probe compiled against `9166f412`:
- `Interim::resize(width=500)` returned `Verdict::AppRefused`; subsequent `take_revision()` returned `Err("Instance(Trap(RangeCount ...))")` both immediately and after a valid button press, and `resize_with_insets(width=500, default)` returned `Verdict::Idle`.
- `Drawing::resize(width=500)` returned `Verdict::AppRefused`; subsequent `take_canvas_revision()` returned `Err("Instance(Trap(RangeCount ...))")`.
- `Interim::resize_with_insets` (`stage_viewport`) was tested with both a trapping width + `top = 62.0` insets and an inset-only trap (`safeAreaTop == 62`): in both cases it returned `Verdict::AppRefused`, `kernel.env().top` was restored to `0.0`, `take_revision()` returned `Ok(None)`, and follow-up `resize_with_insets` behaved cleanly.
- Siblings checked: `engine/interim/src/lib.rs:924-932` (`engine!` macro covering `Interim`, `Calling<S>`, `Interim<CapturedInputs<..>>`, `Selected<INPUTS>`) and `engine/interim/src/drawing.rs:734-741` (`Drawing::resize`) are affected; `engine/interim/src/viewport.rs:49-77` (`stage_viewport`) is not affected; `engine/shell/src/host.rs:137-145` (`Shell::resized`) writes `self.viewport = viewport;` before `self.layout()` with the same missing rollback pattern (currently lower risk because `Shell::layout()` at `engine/shell/src/host.rs:75-92` has no `exactViewport` runner commit, only `kernel.set_root_font_size` and `compute_layout`, but should also restore `self.viewport` on `Err`).

**Suggested fix and regression test:**
1. In `Engine::resize` (`engine/interim/src/lib.rs:924-932`) and `Shell::resized` (`engine/shell/src/host.rs:137-145`), save `let previous = self.viewport;` before setting `self.viewport = viewport;` and restore `self.viewport = previous;` if `self.layout()` returns `Err`. In `layout_input()` (`engine/interim/src/host.rs:13-17`), also roll back `runner.set_viewport` if `runner.set_root_font_size` fails after `viewport_committed`.
2. Add a regression test in `engine/interim/tests/` that triggers a trapping `exactViewport()` view on `Interim::resize` and `Drawing::resize`, asserts `Verdict::AppRefused`, and asserts that subsequent `take_revision()` / `take_canvas_revision()` and unrelated button presses continue to succeed at the previous viewport.

### Siblings checked

engine/interim/src/lib.rs:924-932 (Interim, Calling, CapturedInputs, Selected via engine! macro — affected); engine/interim/src/drawing.rs:734-741 (Drawing::resize — affected via self.core.resize); engine/interim/src/viewport.rs:49-77 (stage_viewport — NOT affected because self.viewport is updated after runner.set_viewport and Runner::replace_viewport at runner/src/runner/viewport.rs:131-134 restores kernel.env on Err); engine/shell/src/host.rs:137-145 (Shell::resized — same pattern without rollback on Err, though Shell::layout has no exactViewport resource).
