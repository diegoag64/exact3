# Host::scroll_input and projected Host::observed scrolls bypass admission staleness and publishable checks; Host::observed mishandles mounted_only bindings

**Status:** Closed
**Systems:** engine/host (live input admission for scroll and routed observations)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Cleared `Admission::stamp` in `Host::forget_input_stamp`, refreshed stale admission stamps and checked publishability on projected scroll admission, and switched `Host::observed` to check `state.live_bindings().is_none()`.
**Severity:** P2
**Related:** LLP 1184 (Implicit state machines / Out of order)

Verification: verified by running.

At `9166f412`, `engine/host/src/lib.rs` has two live-admission defects affecting projected scrolls and `mounted_only` scroll bindings:

1. **Projected scroll admission bypasses staleness and `state.publishable` (`engine/host/src/lib.rs:413-454`, `:526-539`):**
   - When `select_scroll_admission` is installed (done by `Interim::planned` at `engine/interim/src/lib.rs:430-435` for plans containing a `ScrollView` or `List`), `Host::observed` handles `Observed::Scroll` (`phase != Phase::Cancelled`) at `:527-539` and returns before checking `self.stale(&state, kernel, facts)` (`:545`) or `state.publishable` (`:564`).
   - **(a) Unpublishable scene:** after a revision has published (`revision >= 1`), if a subsequent commit makes an unrelated node unpublishable (`state.publishable == false`), `Host::shown`, `Host::live_control`, non-scroll `Host::observed`, and the non-projected `Observed::Scroll` fallback (`:540-570`) all drop input, while projected `Observed::Scroll` silently admits the scroll. (Pre-publication `Host::scroll_input` surviving an unrelated refusal is intentional per `engine/interim/src/scroll_checks.rs:321`, whereas `Observed::Scroll` only runs once a revision is held.)
   - **(b) Stale stamp / `forget_input_stamp()`:** both `Host::scroll_input` (`:413-424`) and projected `Host::observed` (`:527-539`) pass `&self.input.borrow()` straight into `mounted_scroll` without checking `state.since(kernel)` or `state.kernel_epoch(kernel)`. After `Host::forget_input_stamp()` (`:244-246`, called by `Interim` at `engine/interim/src/host.rs:167` on a `CommitRefused` turn with `scrollIntoView` or `ReorderFor`) or any unretained kernel mutation, `mounted_scroll` reads stale `state.bindings` and stale `state.authored_inert`, admitting scrolls on newly covered or inert scrollers (when `state.authored_inert` is stale `false`, `scene/src/live_input.rs:1051` skips ancestor `PropId::Inert` checks completely). In addition, `Host::forget_input_stamp()` (`:244-246`) clears only `published_epoch` and leaves `stamp` set, so `Admission::authored()` (`:88-106`) does not re-read `kernel.has_prop(PropId::Inert)` if an unfinished document commit mutated `PropId::Inert` without advancing `kernel.epoch()`.

2. **`Host::observed` checks `state.bindings.is_none()` instead of `state.live_bindings().is_none()` (`engine/host/src/lib.rs:548`):**
   - Unlike `Host::live_control` (`:389`), which checks `state.live_bindings().is_none()`, `Host::observed` checks `state.bindings.is_none()` at `:548` and then passes `state.live_bindings()` at `:564`.
   - When `Host::select_scroll_bindings()` (`:201-207`, installed via `SelectedRouter::mounted_scroll_bindings` at `engine/interim/src/lib.rs:431-433` when `input_bindings` is omitted) is active, `state.bindings` is `Some` and `state.mounted_only` is `true`, so `state.live_bindings()` is `None`. When `stale == false` and `authored_inert == true`, `:548` evaluates `false`, skipping the `current()` walk even with `!facts.visits.is_empty()`, and `:564` calls `live_target(&reader, target, LiveInput::Value, None)`, which passes `active = |_| false` and `covered = |_| false` to `attached()` (`scene/src/live_input.rs:1039`), dropping valid `Observed::Value` / `Observed::Composition` edits inside an active modal sheet under an inert ancestor.

### Triggering sequences
1. **(1a):** On `Interim` with `Links::ALL` and a `ScrollView`/`List`, publish revision 1, commit an unpublishable sibling (e.g., `role="doc-abstract"`), then post `Event::Observed` (`Observed::Scroll`, `Phase::Changed`).
2. **(1b):** On `Interim` with `Links::ALL` and a `List` + `scrollIntoView`, run an action that moves visit coverage onto a scroller's outlet in phase 1 and aborts in phase 2 (`CommitRefused`, invoking `forget_input_stamp()`), then post `Event::Scroll` or `Event::Observed` (`Observed::Scroll`) on the covered scroller; or apply an unretained `PropId::Inert = true` commit on `Host` with `select_scroll_admission` and call `scroll_input` / `observed(Scroll)`.
3. **(2):** On `Interim` (with a router providing `mounted_scroll_bindings` and `input_bindings: None`) or `Host` with `select_scroll_bindings()`, publish revision 1 with an editable `input` inside an active modal sheet (`navigationPresentation="modal"`) under an `inert=true` ancestor, then send `Observed::Value` or `Observed::Composition` (`Phase::Changed` / `Phase::Completed`).

### Actual vs. expected
- **Actual:** (1a) `Observed::Scroll` returns `Verdict::Accepted` while `Shown(Press)` and `Observed(Value)` return `Verdict::Dropped`; (1b) the scroll after `CommitRefused` / unretained `Inert` returns `Verdict::Accepted` even though `walk()` reports the scroller inert; (2) `Observed::Value` on the active modal sheet returns `Verdict::Dropped` even though `walk()` reports `!inert` and `Host::shown` accepts it.
- **Expected:** Per `engine/host/tests/input_admission.rs:398,1187,1226`, `engine/host/tests/input_admission/authored_inert.rs:104,124`, and `Host::live_control` (`engine/host/src/lib.rs:389`), post-publication `Observed::Scroll` must respect scene publishability, projected scroll admission must refresh stale stamps/bindings (including after `forget_input_stamp()`), and `Host::observed` must use `state.live_bindings().is_none()` at `:548`.

### Verification and sibling check
Verified by running standalone Rust probes against the `9166f412` build artifacts:
- (1a) `Interim` (`Links::ALL`) with unpublishable sibling (`role="doc-abstract"`): `shown_press=Dropped`, `obs_value=Dropped`, `obs_scroll=Accepted`.
- (1b) `Interim` (`Links::ALL`) after `CommitRefused` `scrollIntoView` covering the scroller's outlet: `walk()` reported `inert=true`, `shown_press=Dropped`, while whichever scroll arrived first (`Event::Scroll` or `Event::Observed(Scroll)`) returned `Verdict::Accepted` (the second dropped only because the first admitted scroll's `finish_turn` ran `retain_with`). On `Host` directly after unretained `PropId::Inert = true`, `scroll_input` returned `true` and `observed(Scroll)` returned `Ok(Some(Event::Scroll { .. }))`.
- (2) On both `Interim` (with `input_bindings: None`, `mounted_scroll_bindings: Some(Host::select_scroll_bindings)`) and `Host` directly, `walk()` reported `inert=false` and `Host::shown` accepted `Event::Text`, while `Observed::Value` returned `Verdict::Dropped`.

Sibling sites checked:
- `Host::live_control` (`engine/host/src/lib.rs:388-409`) checks `stale`, `state.live_bindings().is_none()`, and `state.publishable`.
- `Host::shown` (`engine/host/src/lib.rs:352-372`) checks `stale` and `state.publishable`; note a related edge in `Interim::planned` (`engine/interim/src/lib.rs:425-429`) where non-native builds with `input_bindings: None` and `mounted_scroll_bindings: Some` do not set `walk_coverage = true`.
- `engine/host/tests/input_admission/no_inert_work.rs:244-292` (`standalone_header`) and `engine/interim/src/scroll_checks.rs:321` (`first_posted_scroll_survives_a_scene_refusal`) constrain fixes to preserve O(depth) unrouted header scrolls and pre-publication posted scrolls.

### Suggested fix and regression test
- In `Host::forget_input_stamp()` (`engine/host/src/lib.rs:244-246`), clear `self.input.get_mut().stamp = None` in addition to `published_epoch = None` so `kernel_epoch(kernel)` becomes `None` and `authored()` / `bindings` refresh.
- In `Host::scroll_input` and projected `Host::observed`, if `state.kernel_epoch(kernel) != Some(kernel.epoch())` (or `state.since(kernel) != Some(kernel.epoch())` when `bindings` is `Some`), refresh `Admission` (using `AdmissionCheck::Mounted` for `scroll_input` so pre-publication scrolls do not trigger scene publication, and `AdmissionCheck::Committed` / publishability check for `observed`) before calling `mounted_scroll`.
- In projected `Host::observed` (`:527-539`), drop `Observed::Scroll` when `state.since(kernel) == Some(kernel.epoch()) && !state.publishable` (and when a routed/stale check determines the live scene is unpublishable), while preserving the O(depth) warm path for `standalone_header`.
- Change `engine/host/src/lib.rs:548` from `state.bindings.is_none()` to `state.live_bindings().is_none()`.
- Add regression tests in `engine/host/tests/input_admission/` and `engine/interim/tests/host.rs` covering (1a), (1b), and (2).

### Siblings checked

engine/host/src/lib.rs:352-372,388-409,244-246, engine/interim/src/lib.rs:425-435, engine/host/tests/input_admission/no_inert_work.rs:244-292, engine/interim/src/scroll_checks.rs:321-402
