# ImageScene::sizes discards ImageSource::kind, letting stale symbol or asset natural sizes overwrite same-named images of another kind

**Status:** Closed
**Systems:** exact-engine-images (ImageScene::sizes / ScopedImageScene::sizes / Imaged::image_sizes)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Updated `ImageScene::sizes` to resolve and compare both `(kind, source)` between the held `ImageSource` row and the live kernel `PropId::ImageSource`.
**Severity:** P2
**Related:** LLP 1184 (Dropped plumbing)

Verification: verified by running.

At `9166f412`, `ImageScene::sizes` (`engine/interim/src/images.rs:575-586`, also invoked via `ScopedImageScene::sizes` at `engine/interim/src/images.rs:685-695`, `Imaged::image_sizes_scoped` at `:764-766`, `Imaged::image_sizes` at `:799-803`, and the Apple image FFI `exact_images_sizes` at `apple/images/src/lib.rs:327`) compares a reported `ImageSize` against the held snapshot and the live kernel node by stripping `"symbol:"` into `exact_kernel::apple_symbol_name` and comparing only the bare string, explicitly ignoring `ImageSource::kind` (`row.is_some_and(|(_, s)| *s == size.source) && current == Some(size.source.as_str())`). Because `scene/src/image.rs:14-23` maps `"symbol:add"` to `(kind = 2, "plus")` and bundled asset `"plus"` to `(kind = 1, "plus")`, a live kind transition between a symbol and an asset with the same display name passes validation before the next revision is published.

**Reachable trigger:**
Through `Imaged::image_sizes`, `ScopedImageScene::sizes`, or `exact_images_sizes` (`apple/swift/ImageHost.swift:46-66, 80-98` non-Canvas `#else` path -> `apple/images/src/lib.rs:327`):
1. Mount an app containing `image (changed ? "plus" : "symbol:add") width=96` (or the reverse, `changed ? "symbol:add" : "plus"`), publish and acknowledge revision 1 (held `ImageSource` row is `(kind: 2, "plus")` or `(kind: 1, "plus")`).
2. Dispatch the `change` action so the live kernel `PropId::ImageSource` changes kind while keeping the same resolved display name `"plus"`, before taking revision 2.
3. Deliver a delayed `ImageSize { session: 7, revision: 1, node, generation, source: "plus", width: 320., height: 120. }` to `image_sizes` / `image_sizes_scoped`.

**Actual vs. expected:**
- **Actual:** `ImageScene::sizes` matches `(_, "plus")` against `"plus"`, returns `Verdict::Accepted`, records a turn, and calls `kernel.set_intrinsic_size(node, Some((320., 120.)))`, overwriting the newly selected asset (or symbol) with the stale dimensions from the previous source kind and publishing the wrong laid-out height (`36.0`) in revision 2.
- **Expected:** `ImageScene::sizes` compares both `(kind, resolved_source)` between the held `ImageSource` row and the live `PropId::ImageSource` (using `0` HTTP(S), `1` asset, `2` symbol, matching `scene/src/image.rs:14-23`) and returns `Verdict::Dropped` without mutating the kernel or recording a turn when the kinds differ. Established by `rules/RULES.md` P14, sibling `Drawing::image_sizes` (`engine/interim/src/drawing_images.rs:64-88`), and its regression test `image_reports_cannot_cross_source_kinds_with_the_same_display_name` (`engine/interim/src/drawing_tests.rs:620-675`).

**Verification and sibling sweep:**
Verified by running a standalone probe compiled against `9166f412` (`exact-engine-images` + `exact-engine-interim`):
- `symbol -> asset` (`"symbol:add"` to `"plus"`) via `Imaged::image_sizes`: rev 1 row was `(2, "plus")`; after toggling `changed = true`, the stale report returned `Verdict::Accepted` (`turns_delta = 1`), set `intrinsic = Some((320.0, 120.0))`, and rev 2 published row `(1, "plus")` with height `36`.
- `asset -> symbol` (`"plus"` to `"symbol:add"`) via `Imaged::image_sizes_scoped` (`ScopedImageScene::sizes`): rev 1 row was `(1, "plus")`; after toggling `changed = true`, the stale report returned `Verdict::Accepted` (`turns_delta = 1`), set `intrinsic = Some((320.0, 120.0))`, and rev 2 published row `(2, "plus")` with height `36`.
- Siblings checked: `Drawing::image_sizes` (`engine/interim/src/drawing_images.rs:64-88`) already compares `(kind, resolved_name)` and is safe; `apple/swift/ImageHost.swift:48-56` checks `current?.kind == row?.kind` in its `#if CANVAS` branch (`:51-52`), whereas its `#else` (`exact_images_sizes`) branch (`:55`) omits that check (worth aligning as defense in depth because `ImageSize` carries no `kind` and `ImageScene::sizes` permits `size.revision <= held.header.revision`).

**Suggested fix and regression test:**
1. In `ImageScene::sizes` (`engine/interim/src/images.rs:575-586`), compute `current` as `Option<(u32, &str)>` using the same `(0/1/2, resolved)` mapping as `scene/src/image.rs:14-23` and `engine/interim/src/drawing_images.rs:64-75`, compare `current == row.map(|(r, s)| (r.kind, s.as_str()))` (handling empty/cleared sources consistently so an unresolved symbol with empty display name cannot alias an empty asset source), and verify the resolved source equals `size.source`.
2. Add a regression test in `engine/interim/tests/images.rs` (mirroring `engine/interim/src/drawing_tests.rs:620-675`) covering both `"symbol:add" -> "plus"` and `"plus" -> "symbol:add"` on `Imaged::image_sizes` and `ScopedImageScene::sizes`, asserting `Verdict::Dropped`, zero new turns, and unchanged intrinsic dimensions.

### Siblings checked

engine/interim/src/images.rs (ImageScene::sizes, ScopedImageScene::sizes, Imaged::image_sizes_scoped, Imaged::image_sizes — all affected); apple/images/src/lib.rs:327 (exact_images_sizes — calls ImageScene::sizes); engine/interim/src/drawing_images.rs:64-88 (Drawing::image_sizes — already compares (kind, resolved_name), safe); apple/swift/ImageHost.swift:48-56 (#if CANVAS checks current?.kind == row?.kind, #else non-Canvas path omits that check).
