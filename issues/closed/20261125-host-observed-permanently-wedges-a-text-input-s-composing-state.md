# Host::observed permanently wedges a text input's composing state when composition ends on a newer revision, disabled/pointer-events-none field, or unpublishable/detached scene

**Status:** Closed
**Systems:** engine/host (composition authority and scene publication)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Retired active composition entries in `Host::observed` across prior-revision, held-target, and live-admission drops and cleared composing state in `Host::republish_after_replay`.
**Severity:** P2
**Related:** LLP 1184 (Implicit state machines / Out of order / Mid-flight cancellation and teardown)

Verification: verified by running.

At `9166f412`, `Host::observed` in `engine/host/src/lib.rs` fails to remove the active entry from `self.composing` when a composition's `Phase::Completed` or `Phase::Cancelled` observation is dropped along several admission paths:

- **Prior revision (`engine/host/src/lib.rs:484-486`):** `if o.revision != reader.revision()` returns `Err(Verdict::Dropped)` before `retire` is computed at `:496-505`.
- **Disabled or `pointer-events: none` field (`engine/host/src/lib.rs:513-524`):** on `!held`, removal of `self.composing` is gated on `self.scene.snapshot().inert(o.node)` (`:516`), which is `false` when `held_target` refused the node due to `Disabled` (`TargetRefusal::Kind`, `scene/src/read.rs:476,493`) or `pointer-events: none` (`TargetRefusal::Pointer`, `scene/src/read.rs:470`).
- **Unpublishable scene or detached node (`engine/host/src/lib.rs:550-576`):** on `!live`, removal is gated on `retire && blocked` (`:572`). `blocked` is `false` when `!state.publishable` (`:567`), when `self.current()` returns `Err` (`:553`), or when the node is detached without destruction (`!attached`, `:555-560`).
- **Replay handoff (`engine/host/src/lib.rs:865-868`):** `Host::republish_after_replay` (called via `Interim::finish_journal_replay` -> `discard_replayed_dialogs` at `engine/interim/src/dialog_presentation.rs:819`) resets scene flight for a new presenter without clearing `self.composing`.

Because `Host::retain_with` (`engine/host/src/lib.rs:231-232`) retains `self.composing` entries as long as `kernel.node(node)` keeps the same generation, a wedged `(gen, old_interaction, old_text)` entry causes `:579-583` to drop every subsequent `Observed::Value` and `Observed::Composition` carrying a newer interaction id, and causes `RECEIPTS` (`:39`, `scene/src/receipts.rs:206-212`) and `Host::walk` (`:304-313`) to overwrite the field's published text with the stale pre-composition snapshot on every future revision until the node is destroyed.

### Triggering sequence
1. Publish revision 1 containing an editable `input` node (generation `g`, text `"start"`), and deliver `Event::Observed` (`Observed::Composition`, `Phase::Began`, `revision: 1`, `interaction: 1`) through `Interim` or `Shell`. `self.composing` records `(g, 1, "start")`.
2. Trigger any of:
   - **(a) Newer revision:** commit any update (e.g., sibling text or background write) and call `take_revision()` to publish revision 2, then deliver the in-flight `Observed::Composition` (`Phase::Completed` or `Phase::Cancelled`, `revision: 1`, `interaction: 1`).
   - **(b) Disabled / `pointer-events: none`:** set `disabled=true` (or `pointer-events: none` under `exact_native`), publish revision 2, deliver `Observed::Composition` (`Phase::Completed` or `Phase::Cancelled`, `revision: 2`, `interaction: 1`), then re-enable the field in revision 3.
   - **(c) Unpublishable scene or temporary detachment:** make an unrelated node unpublishable (e.g., an unsupported ARIA role) or detach the input via `SetChildren` without destroying it, deliver `Observed::Composition` (`Phase::Completed` or `Phase::Cancelled`, `revision: 1`, `interaction: 1`), then repair the scene or reattach the node.
   - **(d) Journal replay:** replay a journal containing an open composition and call `republish_after_replay()`.
3. Deliver a new edit (`Observed::Value` or `Observed::Composition`, `interaction: 2`) on the current revision.

### Actual vs. expected
- **Actual:** `Host::observed` returns `Err(Verdict::Dropped)` for interaction 2 and every later interaction, and every published revision / `walk()` replaces the field's text with `"start"` even after authored updates.
- **Expected:** Per `LLP 1172.023.000` §5 (composition authority returns at `completed` or `cancelled`), `engine/host/tests/input_admission/authored_inert.rs:171-232` (`refused_composition_completion_retires_only_its_interaction`), and `engine/interim/tests/presenter.rs:356-388`, dropping a `Completed` or `Cancelled` observation matching the active `(node_generation, interaction)` must retire `self.composing` so future interactions are accepted and authored text is published; `republish_after_replay` must likewise drop stale composition state from the previous presenter.

### Verification and sibling check
Verified by running standalone Rust probes against the `9166f412` build artifacts:
- Through `Interim`: reproduced both (a) prior-revision drop (`interaction 2` -> `Verdict::Dropped`, published text stuck at `"start"` while kernel held `"authored"`) and (b) disabled-field drop (`interaction 2` -> `Verdict::Dropped`, published text stuck at `"start"`).
- Through `Host`: reproduced (a), (b) disabled, (c) unpublishable scene and detached/reattached node, and (d) `republish_after_replay`.
- The `pointer-events: none` sub-case under `cfg(exact_native)` was verified by reading `scene/src/read.rs:470` and `engine/host/src/lib.rs:513-524` (the available rlib was built without `exact_native`).

Sibling sites checked:
- `engine/interim/src/lib.rs:819` and `engine/shell/src/host.rs:110` both call `Host::observed` and are affected through it.
- `scene/src/receipts.rs:117-121,206-212,465` only mirrors the `composing` map passed from `Host` and marks the node dirty once `Host::composing` drops the entry.
- `apple/swift/Field.swift:103,174-185,277-284`, `web/src/control/emission.rs:184-185`, and `web/src/control/row-input.js:1` clear host-side composition flags unconditionally on end/removal and do not share this bug.

### Suggested fix and regression test
- Validate `o.session`, `o.generation`, `Observed::of(o.kind)`, and `Phase::of(o.phase)` before checking `o.revision != reader.revision()`, compute `retire` (keeping the `Facts::KEEP_BLOCKED_COMPOSITION` debug seed check), and remove `o.node` from `self.composing` whenever `retire` holds and the observation is dropped with `o.revision <= reader.revision()` (including prior-revision, `!held`, and `!live` drops).
- Call `self.composing.clear()` in `Host::republish_after_replay`.
- Add regression tests in `engine/host/tests/input_admission/authored_inert.rs` and `engine/interim/tests/presenter.rs` covering composition completion/cancellation dropped due to a newer revision, `Disabled`, `pointer-events: none`, an unpublishable sibling, temporary detachment, and `republish_after_replay`.

### Siblings checked

engine/interim/src/lib.rs:819, engine/shell/src/host.rs:110, scene/src/receipts.rs:117-121,206-212,465, apple/swift/Field.swift:103,174-185,277-284, web/src/control/emission.rs:184-185, web/src/control/row-input.js:1
