# Renderer::forget(view) with Post registered leaks every post-effect payload and re-inserts a zombie ViewState

**Status:** Closed
**Systems:** render-core, post
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Run the post forget hook after `draw_looks` tears down gone overlay rows and skip empty gone post syncs so payloads are freed and no zombie `ViewState` is re-inserted.
**Severity:** P2
**Related:** LLP 1184 (Mid-flight cancellation and teardown)

Verification: verified by running.

At `9166f412`, `Renderer::forget` (`game/render-core/src/renderer.rs:1101-1138`) invokes `(hooks.forget)(self, view, &seat)` at `1109-1111` **before** calling `self.draw_looks(Some(view), &Looks::default(), rows, false, (true, true), ...)` at `1116-1123`.

1. `post::forget` (`game/render-core/src/post.rs:94-100`) calls `Post::forget_view(view)` (`game/post/src/lib.rs:688-692`), deleting `view`'s `ViewState` (and discarding `state.active` along with all its `PayloadId`s) from `Post.views`.
2. Immediately afterward, `Renderer::forget` calls `self.draw_looks` with `scope = Some(view)` and `gone = true`. Because `draw_looks` never skips a post producer on a view scope (`if rows.is_empty() && moved.is_empty() && !(scope.is_some() && slot.registered.post.is_some()) { continue; }` at `game/render-core/src/renderer.rs:992-997`), `Post::sync` (`game/post/src/lib.rs:561-631`) runs unconditionally for the forgotten view.
3. Finding no entry for `view` in `self.views`, `Post::sync` (`566-575`) pushes a fresh empty `ViewState { id: view, tick, active: Vec::new(), scheduled: None }` back into `self.views`.
4. For every gone effect row in `changes.ordered()`, `OrderedChange::pair` returns `None` (`game/render-core/src/producer.rs:527-535`), and `found` in the empty `state.active` is `None` (`game/post/src/lib.rs:595-630`), so `out.remove` and `out.free_payload(active.payload)` are never called.
5. The fallback cleanup loop in `Renderer::forget` (`game/render-core/src/renderer.rs:1125-1136`) removes leftover records directly via `slot.store.remove(&key, &mut self.poses.instances, false)`. `Store::remove` (`game/render-core/src/records.rs:663-698`) decrements payload reference counts via `self.name(..., false)` (`679`) but never calls `self.payloads.give(...)` and never increments `counters.records_removed`.

**Trigger:** Register `Post::builtins()` (or any `Post`) on a `Renderer`, advance/sync a `View` (with or without post effects declared via `ViewPost::post`), and call `renderer.forget(view.id())`.

**Actual vs. expected:**
- **Actual:** Every active post effect's `PayloadId` slot is permanently leaked (neither returned to `Payloads.free` nor truncated from `Payloads.high`/`mirror`/GPU storage buffer), `counters.records_removed` stays `0`, and a zombie empty `ViewState` entry is permanently left in `Post.views` (even for forgotten views that never declared post effects, growing linear scans over `Post.views` monotonically).
- **Expected:** Per `Renderer::forget`'s doc contract (`game/render-core/src/renderer.rs:1099-1100`) and `game/render-core/tests/defects.rs:671` (`a_view_that_is_forgotten_frees_its_records_its_payloads_and_its_pose_slots`), forgetting a view must free every post-effect record and `PayloadId` (so subsequent views reuse slot `0`) and leave no `ViewState` for that view in `Post.views`.

**Verification and siblings:**
- **Verified by running** a standalone probe against `exact-game-render-core` and `exact-game-post` that repeatedly synced and forgot `ViewId(0)` through `ViewId(9)` with one `Vignette` effect (`PAYLOAD_BYTES = 272`): `Command::WriteBuffer` payload offsets grew monotonically (`0, 272, 544, 816, 1088, 1360, 1632, 1904, 2176, 2448`) instead of reusing offset `0`, and `renderer.counters().records_removed` stayed `0` across all forgets.
- **Siblings checked:** `PixelHook::forget` (`game/render-core/src/renderer.rs:1102-1104`, `game/render-core/src/pixel.rs:261-263`) is unaffected because `PixelState::sync` (`game/2d/src/pixel.rs:116-123`) is a no-op with no payloads or re-inserted view state. `LayerHooks` (`game/render-core/src/layers.rs`) holds no per-view state. Other `Producer` implementations (`Sprites`, `Tiles`, `Meshes`) use the default no-op `Producer::forget_view`.

**Suggested fix and regression test:**
- In `Renderer::forget` (`game/render-core/src/renderer.rs:1109-1123`), move `if let Some((_, hooks)) = self.post { (hooks.forget)(self, view, &seat); }` to **after** `self.draw_looks(...)` (so `Post::sync` sees `state.active`, removes its records and frees every `PayloadId` via `out.free_payload`, and `Post::forget_view` then deletes the `ViewState` without re-insertion). Also skip invoking `Post::sync` during `draw_looks` when `gone && rows.is_empty()` to avoid even a transient allocation for effect-free forgotten views.
- Add a regression test in `game/post/tests/pictures.rs` (alongside `a_recreated_view_gets_a_schedule_and_retires_old_targets`) verifying that forgetting a view with active post effects increments `records_removed`, causes the next view's post payload `WriteBuffer` to reuse offset `0` without growing the payload buffer, and leaves no entry in `Post.views`.

### Siblings checked

Checked PixelHook::forget (game/render-core/src/pixel.rs:261-263; PixelState::sync is a no-op), LayerHooks (game/render-core/src/layers.rs; no per-view state), and all other Producer impls (Sprites, Tiles, Meshes use the default no-op forget_view). None share this teardown-before-sync ordering bug.
