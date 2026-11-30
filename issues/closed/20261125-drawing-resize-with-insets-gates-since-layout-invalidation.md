# Drawing::resize_with_insets gates since_layout invalidation behind cfg(exact_app_calls), stranding layout and canvas redraws

**Status:** Closed
**Systems:** exact-engine-interim (Canvas 2D Drawing / InsetViewport)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Removed the `cfg(exact_app_calls)` gate around `self.since_layout = None` in `Drawing::resize_with_insets` so layout invalidation runs unconditionally on accepted inset resizes.
**Severity:** P2
**Related:** LLP 1184 (Two sources of truth)

Verification: verified by running.

At `9166f412`, `InsetViewport::resize_with_insets` for `Drawing<S>` (`engine/interim/src/drawing.rs:774-793`) gates clearing `self.since_layout = None;` behind `#[cfg(exact_app_calls)]` (`engine/interim/src/drawing.rs:785-788`). When `exact_native` and `exact_canvas_draw` are enabled without `exact_app_calls` (the standard native Canvas configuration listed in `engine/api/tables/completions.toml:18-19` and built for `ResidentKind::Canvas` in `apple/tool/src/build/prebuilt.rs:154`), `stage_viewport` (`engine/interim/src/viewport.rs:49-77`) updates `self.viewport` and `kernel.env` (`kernel/src/kernel/environment.rs:242-338`) without running layout or advancing `kernel.epoch()` whenever no `exactViewport` resource commits (or when only `viewport.font` or unread insets change). Because `Drawing::prepare_layout` (`engine/interim/src/drawing.rs:368-386`) skips `self.core.interim().layout()` whenever `self.since_layout == Some((kernel.incarnation(), kernel.epoch()))`, `self.since_layout` remains stale after `resize_with_insets` returns `Verdict::Accepted`.

**Reachable trigger:**
From the native host viewport path (`apple/swift/Viewport.swift:152` -> `exact_session_resize_with_insets` in `apple/src/viewport.rs:16` / `apple/src/captured_viewport.rs:20` -> `SessionDrawing::take` in `apple/canvas/session.rs:113-116`) or directly via `Drawing<Declared>`:
1. Build with `--cfg exact_native --cfg exact_canvas_draw` (without `--cfg exact_app_calls`).
2. Open a Canvas 2D app without an `exactViewport` resource (e.g., a `column` with `padding-top="env(safe-area-inset-top)"` containing a `canvas` sized `"100%"`), take and acknowledge the first frame (populating `self.since_layout`).
3. Call `engine.resize_with_insets(new_viewport, new_insets)` with a new size, font size, or safe-area insets (returns `Verdict::Accepted`), then call `take_draws()`, `deliver()` for a pre-resize draw capability, or `take_canvas_revision()`.

**Actual vs. expected:**
- **Actual:**
  1. `take_draws()` skips layout in `prepare_layout()`, sees unchanged `publication_serial` in `draws.laid_out()`, and returns empty `Vec` — no redraw is scheduled for the resized/re-inset canvas.
  2. `deliver()` on a parked pre-resize draw capability skips layout (`drawing.rs:425`), sees unchanged `publication_serial` in `draws.check_layout()` (`drawing.rs:434`), and returns `Verdict::Accepted` for the stale pre-resize drawing instead of `Verdict::StaleGeneration`.
  3. `take_canvas_revision()` runs `refresh()` (`drawing.rs:873`, skipped) before `self.core.take_revision()` (`drawing.rs:895`, which finally lays out the scene), publishing the resized canvas node geometry with `drawings: []` (no `reset: true` cleared `CanvasDrawing`) and `take_draw_retirements(): []`.
  4. After `refuse_canvas()` on a whole revision (`drawing.rs:862`), calling `resize_with_insets` leaves `input_stamp()` (`drawing.rs:322-329`) unchanged because `refresh()` skipped layout, so `waits_after_refusal()` (`drawing.rs:331-345`) returns `true` and `take_canvas_revision()` stays stranded returning `Ok(None)`.
- **Expected:** `Drawing::resize_with_insets` unconditionally clears `self.since_layout = None` on `Verdict::Accepted` so the next `prepare_layout()` / `refresh()` lays out at the staged viewport and insets, retires stale in-flight draw replies with `Verdict::StaleGeneration`, schedules geometry redraws and cleared drawings with recorder retirements, and unblocks whole-revision refusal recovery. Established by `engine/api/src/lib.rs:505-511` (`InsetViewport`), `engine/api/src/drawing.rs:3-6`, `engine/api/tables/completions.toml:18-19`, and sibling `Drawing::image_sizes` (`engine/interim/src/drawing_images.rs:131`).

**Verification and sibling sweep:**
Verified by running a standalone probe compiled with `RUSTFLAGS="--cfg exact_native --cfg exact_canvas_draw"` (no `exact_app_calls`) against `9166f412`:
- After `resize_with_insets(500x600, top=44)` returned `Verdict::Accepted`: `take_draws().len() == 0`, `take_draw_retirements() == []`, and `take_canvas_revision()` published the resized canvas node (`y: 44.0, width: 500.0, height: 600.0`) with `drawings.len() == 0`.
- Delivering a pre-resize draw reply after `resize_with_insets` returned `Verdict::Accepted` instead of `Verdict::StaleGeneration`.
- After `refuse_canvas` on frame 1 followed by `resize_with_insets`, `take_canvas_revision()` returned `Ok(None)`.
- Siblings checked: `Drawing::image_sizes` (`engine/interim/src/drawing_images.rs:131`) already clears `self.since_layout = None` unconditionally; `Drawing::resize` (`engine/interim/src/drawing.rs:734-741`) lays out synchronously inside `self.core.resize`; `Drawing::set_platform_dark` (`engine/interim/src/drawing.rs:258-280`) is checked directly via `runner.canvas_drawing_dark()` in `laid_out`/`check_layout`; plain `InsetViewport` impls (`engine/interim/src/viewport.rs:113-132`) do not cache `since_layout`.

**Suggested fix and regression test:**
1. Remove the `#[cfg(exact_app_calls)]` guard around `self.since_layout = None;` in `Drawing::resize_with_insets` (`engine/interim/src/drawing.rs:785-788`).
2. Add a `#[cfg(exact_native)]` test (not gated on `exact_app_calls`) in `engine/interim/src/drawing_tests.rs` that opens a `Drawing<Declared>` canvas app, acknowledges frame 1, calls `resize_with_insets` with new size and insets, and asserts: (a) an in-flight pre-resize draw reply returns `Verdict::StaleGeneration`, (b) `take_draws()` emits a `DrawCause::Geometry` request with the updated box, (c) `take_draw_retirements()` retires the old recorder and `take_canvas_revision()` carries a `reset: true` drawing, and (d) `resize_with_insets` wakes `take_canvas_revision()` after a refused whole revision.

### Siblings checked

engine/interim/src/drawing_images.rs:131 (Drawing::image_sizes, unconditionally clears since_layout); engine/interim/src/drawing.rs:734-741 (Drawing::resize, runs layout synchronously via core.resize); engine/interim/src/drawing.rs:258-280 (Drawing::set_platform_dark, tracked directly via canvas_drawing_dark); engine/interim/src/viewport.rs:113-132 (non-Drawing InsetViewport impls, no since_layout cache).
