# Drawing::new omits Popover from native_blocks, skipping modal HostBlock sizing on alertdialog popovers

**Status:** Closed
**Systems:** exact-engine-interim (Canvas 2D Drawing / native_blocks layout)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Included `PropId::Popover` in `Drawing::new`'s `native_blocks` binding scan so modal `alertdialog` popovers receive the same `HostBlock` sizing as `Interim`.
**Severity:** P2
**Related:** LLP 1184 (Closed vocabularies, wildcards and match order)

Verification: verified by running.

At `9166f412`, `Drawing::new` (`engine/interim/src/drawing.rs:173-180`) precomputes `Selection::native_blocks` by scanning `core.plan.bindings` only for `PropId::NavigationKey` and `PropId::SemanticTag` (plus `core.plan.router.is_some()`):

```rust
native_blocks: core.plan.router.is_some()
    || core.plan.bindings.iter().any(|binding| {
        use exact_kernel::PropId::{NavigationKey, SemanticTag};
        binding.kind == exact_plan::BindingKind::Prop
            && (binding.id == NavigationKey as u16 || binding.id == SemanticTag as u16)
    }),
```

During layout (`engine/interim/src/host.rs:24` -> `engine/interim/src/native.rs:6-14`), `Interim::native_blocks()` returns `Ok(())` immediately whenever `!selection.native_blocks`, skipping its modal-target walk (`engine/interim/src/native.rs:27-34, 65-76`). That walk calls `exact_kernel::invocation::is_modal_target(SemanticTag, AccessibilityRole, Popover)` (`kernel/src/invocation.rs:131-133`), which matches `tag == Some("dialog") || (role == Some("alertdialog") && popover)`, to install `HostBlock { width: BlockAxis::Is(viewport.width), height: BlockAxis::Fit(viewport.height) }` on modal targets.

### Triggering sequence
Compile an unrouted plan under `cfg(exact_native)` + `cfg(exact_canvas_draw)` that uses `column` containers (no `NavigationKey` or `SemanticTag` bindings), a registered `canvas` surface, a modal popover `column id="alert" role="alertdialog" popover="manual"`, and an action calling `showModal("alert")` so dialog commands are selected (`core.select_dialog_commands()` enables `dialog_popovers`, allowing `scene/src/native_dialogs.rs:36` to admit the alert popover). Construct `Drawing::new(core, incarnation, &["rectangle"], 1.)`, call `open("/")`, and call `take_canvas_revision()`.

### Actual vs. expected
- **Actual:** `Selection::native_blocks` is `false` and `Interim::native_blocks()` returns early without installing the host block (`draw_visits()[3] == 0`). The alertdialog popover falls back to the kernel's implied top-layer block (`HostBlock { width: BlockAxis::Fit(viewport.width), height: BlockAxis::Fit(viewport.height) }` in `kernel/src/kernel/block.rs:383-387`), or receives no block at all when `position="sticky"` is authored (`kernel/src/style/top_layer.rs:24-28`). Under `DEFAULT_VIEWPORT` (`390x844`), `Interim` and `Drawing` compute different layout frames for the same alertdialog popover:
  - With `left=16 right=16`: `Interim` computes `x=16, y=0, w=358, h=51`; `Drawing` computes `x=0, y=0, w=64, h=51` (`Fit` unplaces horizontal insets in `kernel/src/kernel/block.rs:293-295`).
  - With wide auto-sized text: `Interim` computes `w=1045.5`; `Drawing` caps at `w=390` (`Fit` sets `max_size.width` in `kernel/src/kernel/block.rs:300-302`).
  - With `position="sticky"`: `Interim` lays it out in its host block at `y=0`; `Drawing` leaves it in normal flow at `y=44`.
- **Expected:** `Drawing` installs the same `HostBlock` constraints on every `is_modal_target` node as non-canvas `Interim` (`engine/interim/src/native.rs:27-34, 65-76`), keeping layout parity for `column id="alert" role="alertdialog" popover="manual"` (the supported modal popover form exercised in `engine/api/tests/completions/dialogs.contract:43` and `engine/api/tests/completions/dialogs.rs:357-363`).

### Verification and siblings checked
Verified by running a standalone probe compiled with `--cfg exact_native --cfg exact_canvas_draw --cfg exact_typography` against `9166f412` (confirmed zero diff to HEAD on cited files), comparing `Interim::take_revision` and `Drawing::take_canvas_revision` on the plans above and observing `draw_visits()[3] == 0` alongside the frame mismatches.

Sibling `plan.bindings` scanners checked: `apple/tool/src/selection.rs:710-725` (`alerts()` checks `popover`, `semanticTag="dialog"`, and `accessibilityRole="alertdialog"`), `engine/interim/src/build.rs:70-78` (`has_native_navigation()`), `engine/interim/src/dialog_commands.rs:5-41` (`dialog_commands_required` / `back_guards_required`), and `apple/tool/src/build/prebuilt.rs:49-54` (`authored_inert`). None share this omission.

### Suggested fix and regression test
In `Drawing::new` (`engine/interim/src/drawing.rs:174-179`), include `PropId::Popover` (or require both `PropId::Popover` and `PropId::AccessibilityRole` in `plan.bindings`) in `native_blocks`. Avoid matching `PropId::AccessibilityRole` alone, because every `button` lowers with a fixed `PropId::AccessibilityRole = "button"` (`contract/lower/src/tags.rs:124-129`), which would unnecessarily enable native-block walks on ordinary button-bearing canvas plans; `is_modal_target` always requires `Popover` when `SemanticTag != "dialog"`. Add a native Canvas 2D regression test asserting identical alertdialog popover frames between `Interim` and `Drawing` for an unrouted plan using `column` containers and `role="alertdialog" popover="manual"` (with insets or wide text), and asserting `draw_visits()[3] == 0` still holds for a button-only canvas plan without popovers.

### Siblings checked

apple/tool/src/selection.rs:710-725 (alerts checks popover, semanticTag=dialog, accessibilityRole=alertdialog); engine/interim/src/build.rs:70-78 (has_native_navigation); engine/interim/src/dialog_commands.rs:5-41; apple/tool/src/build/prebuilt.rs:49-54 (authored_inert)
