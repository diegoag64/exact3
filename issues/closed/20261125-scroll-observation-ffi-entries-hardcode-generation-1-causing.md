# Scroll observation FFI entries hardcode generation=1, causing fatal StaleGeneration refusal whenever dialog commands are selected

**Status:** Closed
**Systems:** apple/inputs, apple/src (UIKit scroll observation bridge)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Stamped scroll observations in exact_clock_shown_scrolled and exact_session_scrolled with the session's published scene generation instead of hardcoding 1.
**Severity:** P1
**Related:** LLP 1184 (Wrong scope)

Verification: verified by running.

At `9166f412`, the non-image scroll observation FFI entries hardcode `generation: 1` when constructing `exact_scene::Observation`:

- `apple/inputs/captured.rs:378-398` (`exact_clock_shown_scrolled`, line 385: `generation: 1`)
- `apple/inputs/entries.rs:23-45` (`exact_session_scrolled`, line 35: `generation: 1`)

### Trigger
Build any non-image, non-canvas iOS app whose plan includes both a `list` (selecting `reports = true` in `apple/tool/src/selection.rs:538-552`) and dialog commands such as `showModal(...)` or `close(...)` (`engine/interim/src/dialog_commands.rs:5-20`), and scroll the `UIScrollView`:
1. `apple/tool/src/build.rs:536-540,615,622,631-678` sets `companion = false`, `reports = true`, `image_reports = false`, selects constructor `exact_clock_shown_create_inputs_dialogs` or `exact_clock_shown_create_styled_inputs_dialogs` (`apple/inputs/captured.rs:588-604`), and binds `exact_session_scrolled = exact_clock_shown_scrolled` (`apple/tool/src/build/captured_inputs.rs:123-128`), linked against the `--cfg exact_native` archive (`apple/tool/src/build.rs:93,100`).
2. Those constructors call `select_dialog_carrier` (`apple/inputs/captured.rs:543-546`) -> `engine.select_dialog_commands()` -> `select_dialog_actions()` (`engine/interim/src/dialog_presentation.rs:358-373`), which calls `dialog_generation(session)` (`engine/interim/src/dialog_presentation.rs:1002-1007`) -> `ReplyStamp::scene_generation()` (`engine/api/src/reply_authority.rs:255-260`) -> `self.scene.select_generation(generation)` (`engine/host/src/lib.rs:873-879`), setting `self.scene.generation()` to `serial + 1 >= 2`.
3. On scroll, `apple/swift/Reports.swift:66,88` calls `exact_session_scrolled` (`exact_clock_shown_scrolled`), which posts `Event::Observed` with `generation: 1` and runs `s.run()`.

### Actual vs. expected
- **Actual:** `Host::observed` (`engine/host/src/lib.rs:473-479`, under `#[cfg(exact_native)]`) compares `o.generation` (`1`) against `self.scene.generation()` (`>= 2`) and returns `Err(Verdict::StaleGeneration)`. `Session::run` (`apple/src/captured_session.rs:70-81`) and `exact_session_run` (`apple/src/lib.rs:281-293`) reject `Verdict::StaleGeneration` with `"turn StaleGeneration; inspect the engine record"` and return `false`, causing `apple/swift/Reports.swift:66` to call `refuse(sessionError())` and cover the app with a fatal refusal overlay on the first scroll. On Canvas builds (`exact_session_scrolled` at `apple/inputs/entries.rs:35`), `Drawing::run` (`engine/interim/src/drawing.rs:584,590`) also skips outer-to-inner revision translation whenever `record.generation != self.scene_generation()`, so enabling dialog commands on Canvas (tracked in `apple/awaited.toml:44-45`) hits the same failure.
- **Expected:** Per `engine/api/src/reply_authority.rs:252-260` (generation `1` is reserved for producers without construction-scoped effects), `engine/host/src/lib.rs:473-479` (observations must carry the scene's active publication generation), and sibling `apple/images/src/lib.rs:373,402` (which stamps `generation: header.generation`), scroll observations must carry the presented snapshot/scene's active generation rather than hardcoded `1`.

### Verification and siblings
Verified by running a standalone Rust probe compiled with `RUSTFLAGS="--cfg exact_native"` against `exact_clock_shown_create_inputs_dialogs` and `exact_clock_shown_scrolled` on a minimal plan containing both `showModal("dlg")` and a `list`:
- Initial revision header: `session=7, revision=1, generation=3`.
- Calling `exact_clock_shown_scrolled(raw, h.session, &target, 50.0)` returned `ok=false`, `err="turn StaleGeneration; inspect the engine record"`.

Siblings checked:
- `apple/inputs/entries.rs:23-45` (`exact_session_scrolled`, also delegated to by `apple/development/src/lib.rs:55` under `exact_apple_canvas`): has the exact same hardcoded `generation: 1` (latent on Canvas until `select_dialog_commands` is wired on Canvas).
- `apple/images/src/lib.rs:373,402` (`exact_images_clock_shown_scrolled`, also delegated to by `apple/development/src/lib.rs:57` on non-Canvas resident builds): correctly uses `generation: header.generation`.
- `engine/interim/src/images.rs:634` and `engine/interim/src/drawing_images.rs:105`: correctly use the snapshot header's `generation`.

### Suggested fix and regression test
Pass the presented `header.generation` from `apple/swift/Reports.swift:37-39,71-89` (or read the engine's active scene generation inside `exact_clock_shown_scrolled` and `exact_session_scrolled`) instead of hardcoding `generation: 1` at `apple/inputs/captured.rs:385` and `apple/inputs/entries.rs:35`. Add a regression test in `apple/inputs/tests.rs` (under `#[cfg(exact_native)]`) creating a session via `exact_clock_shown_create_inputs_dialogs` for a plan with both a modal dialog and a `list`, acknowledging its revision (`header.generation >= 2`), and verifying `exact_clock_shown_scrolled` returns `true` with an accepted scroll turn.

### Siblings checked

apple/inputs/entries.rs:23-45; apple/images/src/lib.rs:365-421; apple/development/src/lib.rs:48-58; engine/interim/src/images.rs:631-641; engine/interim/src/drawing_images.rs:102-112
