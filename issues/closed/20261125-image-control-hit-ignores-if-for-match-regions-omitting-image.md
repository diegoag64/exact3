# image_control_hit ignores if/for/match regions, omitting IMAGE_CONTROL_HIT and swallowing taps on conditional images inside buttons

**Status:** Closed
**Systems:** iOS build feature selection and UIControl hit-testing for images inside regions
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Walked both node.parent and region arm links in selection::image_control_hit via a shared ancestor helper so conditional, looped, and matched images inside controls enable IMAGE_CONTROL_HIT.
**Severity:** P2
**Related:** LLP 1184 (Back doors / Two sources of truth)

Verification: verified by reading.

At `9166f412`, `image_control_hit` walks only `node.parent` links and stops at region boundaries, causing non-resident iOS builds to omit `-D IMAGE_CONTROL_HIT` when an `image` is conditionally rendered or looped inside a control:

- `apple/tool/src/selection.rs:558-569`: `image_control_hit(plan)` checks for a `NodeType::Control` or `NodeType::Pressable` ancestor using `std::iter::successors(image.parent, |parent| plan.node(*parent).parent)`.
- `contract/lower/src/lib.rs:1063-1130`: `Node::When` (`if`/`else`), `Node::Each` (`for`), and `Node::Match` (`match`) all lower arm children with `parent = None` and `arm = Some(arm_id)`, storing the enclosing element (`region.parent`) or outer region arm (`region.arm`) on the `Region` row. Any `image` (or wrapper containing an `image`) inside a region under a `button` or `pressable` has `parent == None` at the arm root, so `image_control_hit` never reaches the enclosing control and returns `false`.
- `apple/tool/src/build.rs:488-491, 1123`: for non-resident iOS builds (`resident.is_none()`), `image_control_hit` is `images && crate::selection::image_control_hit(&plan)` and controls `-D IMAGE_CONTROL_HIT`.
- `apple/swift/ImageView.swift:4-15`: `SceneImageView.point(inside:with:)` returns `false` inside any `UIControl` ancestor only under `#if IMAGE_CONTROL_HIT`.
- `apple/swift/Applier.swift:995-999`, `apple/swift/Style.swift:17-74`, and `apple/swift/NativeAppearance.swift:40-45`: across all combinations of `HOVER` and `VISUAL_STYLE`, `SceneImageView.isUserInteractionEnabled` is set to `true` when enabled, and `sceneHit` returns `SceneImageView` without passing through to its parent control.

### Reachable trigger
Build a standalone or release iOS app (`build_app` / `build_app_from`) containing a `button` or `pressable` whose child `image` is inside an `if`, `for`, or `match` region (for example, `button press=toggle / if active / image "symbol:sf/star.fill" ...`), with no unconditional image inside a control elsewhere in the plan, then tap on the image.

### Actual vs. expected behavior
- **Actual:** `image_control_hit(&plan)` returns `false`, `-D IMAGE_CONTROL_HIT` is omitted, `SceneImageView.point(inside:with:)` is compiled out, and UIKit hit-testing lands on `SceneImageView` (`isUserInteractionEnabled == true`), silently swallowing taps so the enclosing `UIControl`'s `press` handler never fires.
- **Expected:** As stated in `apple/swift/ImageView.swift:6` and `apple/tool/src/selection.rs:557` ("An image below a pressable control must pass the hit to that control."), any image whose runtime parent chain passes through `if`/`for`/`match` regions into a `Control` or `Pressable` must select `-D IMAGE_CONTROL_HIT`, matching sibling `prompt_fields` (`apple/tool/src/selection.rs:727-756`).

### Verification and sibling sweep
Verified by reading `apple/tool/src/selection.rs`, `apple/tool/src/selection_tests.rs`, `apple/tool/src/build.rs`, `contract/lower/src/lib.rs`, `apple/swift/ImageView.swift`, `apple/swift/Applier.swift`, `apple/swift/Style.swift`, and `apple/swift/NativeAppearance.swift` at `9166f412`. Sibling plan-node ancestor walks checked in `apple/tool/src/`:
- `selection.rs:727-756` (`prompt_fields`): already traverses both `node.parent` and `node.arm -> plan.region(plan.arm(id).region).(parent, arm)` (tested in `selection_tests.rs:578-592`).
- `selection.rs:367-382` (`accessibility_hidden`): chains `plan.nodes` parents with `plan.regions` parents (tested in `selection_tests.rs:518-540`).
- `selection.rs:821-836` (`vector_sites`): also walks only `plan.node(id).parent`, but is not currently broken for lowered SVGs because `exact_vector::lower::lower_plan` (`vector/src/lower.rs:179-188, 211-215, 326-328, 369-371`) refuses any `<svg>` containing a region and excludes it from `records`.
- Resident builds (`build.rs:491, 1074`): unconditionally enable `IMAGE_CONTROL_HIT` whenever `images` is true, so only non-resident builds are affected.

### Suggested fix and regression test
Traverse both `node.parent` and `node.arm -> plan.region(plan.arm(id).region).(parent, arm)` in `image_control_hit` (sharing a small ancestor-iterator helper with `prompt_fields`). Add unit tests in `apple/tool/src/selection_tests.rs` covering an `image` inside an `if`, `for`, `match`, and nested region under both `button` and `pressable` (and negative cases where the image is a sibling outside the control).

### Siblings checked

Checked all other exact_plan::Plan ancestor walks in apple/tool/src/: prompt_fields (selection.rs:727-756, already handles node.arm -> region.(parent, arm)), accessibility_hidden (selection.rs:367-382, checks region.parent), vector_sites (selection.rs:821-836, parent-only walk but lower_plan in vector/src/lower.rs:179-188,211-215,326-328,369-371 refuses any svg containing a region so lowered records cannot have region descendants), and resident builds (build.rs:491,1074 force IMAGE_CONTROL_HIT).
