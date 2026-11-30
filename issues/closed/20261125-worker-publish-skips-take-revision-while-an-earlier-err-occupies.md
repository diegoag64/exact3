# Worker::publish skips take_revision while an earlier Err occupies published.revision, permanently stranding a repaired revision with no wake

**Status:** Closed
**Systems:** engine/worker (asynchronous engine mailbox and revision handover)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Tracked deferred revision takes in `State::pending_revision` and notified the worker condvar when `Mailbox::drain` or `Mailbox::take_revision` clears an occupied revision slot.
**Severity:** P2
**Related:** LLP 1184 (Implicit state machines / Halfway failure)

Verification: verified by running.

At `9166f412`, `publish()` in `engine/worker/src/lib.rs:319-323` decides whether to call `e.take_revision()` using:

```rust
let take = {
    let s = shared.state.lock().unwrap();
    s.queue.is_empty() && matches!(s.published.revision, Ok(None))
};
```

When an earlier turn's `e.take_revision()` returned `Err(msg)`, `Host::next` (`engine/host/src/lib.rs:663-675`) leaves `self.flight == false`, and `publish()` stores `Err(msg)` in `s.published.revision` (`engine/worker/src/lib.rs:334-336`). If a subsequent turn runs before the host drains and repairs the scene, `publish()` evaluates `matches!(s.published.revision, Ok(None))` as `false`, skips `e.take_revision()`, pushes the second turn's `Notification::Verdict`, and the worker thread sleeps on `thread.ready.wait(s)` (`:161-164`).

When the host then calls `Mailbox::drain` (`:83-89`) or `Mailbox::take_revision` (`:95-100`), it takes `Err(msg)` and resets `s.published.revision` to `Ok(None)` without notifying `self.shared.ready`. Because the error produced no in-flight `Revision`, the host cannot send `acknowledge` or `refuse`, and the repaired revision remains permanently stranded inside the engine with no wake until an unrelated future call happens to be enqueued.

### Triggering sequence
1. Start `Worker<Interim>` (or `Worker<Shell>`), open `/`, present and acknowledge revision 1.
2. Enqueue Turn 1 committing a scene whose `take_revision()` returns `Err(...)` (e.g., rendering a node with an unsupported ARIA role such as `role="doc-abstract"`). Wait for Turn 1's wake without calling `drain()` yet; `s.published.revision` now holds `Err(...)` and `Host::in_flight()` is `false`.
3. Enqueue Turn 2 repairing the scene and changing displayed state (e.g., removing the invalid node and updating text to `"repaired"`). Turn 2 runs on the worker thread, skips `take_revision()`, records `Notification::Verdict { sequence: 2, verdict: Accepted }`, and sleeps.
4. Host calls `worker.drain()`, receiving `Err(...)` and both turns' `Accepted` notifications.

### Actual vs. expected
- **Actual:** After `drain()`, no wake arrives, subsequent `drain()` calls return `Ok(None)`, and Turn 2's repaired revision is never published unless an unrelated call (such as `turns(0)`, which `engine/worker/README.md:34` forbids presenters from calling on a live thread) wakes the worker.
- **Expected:** Per `engine/worker/README.md:39-40,49-54` (no hidden loss; queued calls coalesce and recovery publishes once settled) and `engine/host/tests/input_admission.rs:398,1226` (scene publication errors recover once a later commit repairs the scene), draining the prior `Err` must not leave the subsequent repaired revision permanently stranded without a wake.

### Verification and sibling check
Verified by running a standalone probe using `Worker<Interim>` built from `engine/worker/src/lib.rs` at `9166f412`:
- Turn 1 (`phase = 1`, `role="doc-abstract"`) populated `published.revision = Err("role \`doc-abstract\` is not in scene/tables/scene.json; add it there")`.
- Turn 2 (`phase = 2`, text `"repaired"`) ran before `drain()`.
- `drain()` returned `Err(...)` and both `Verdict::Accepted` notifications; waiting 150 ms received no wake and a second `drain()` returned `Ok(None)`.
- Calling `w.turns(0)` immediately forced `publish()` to run and delivered revision 2 containing `"repaired"`.

Sibling sites checked:
- Both `Mailbox::drain` (`engine/worker/src/lib.rs:83-89`) and `Mailbox::take_revision` (`:95-100`) clear `s.published.revision` without signalling `self.shared.ready`.
- Both `Interim::take_revision` (`engine/interim/src/lib.rs:957-973`) and `Shell::take_revision` (`engine/shell/src/host.rs:146-157`) leave `in_flight() == false` on `Err`.
- Note also `engine/worker/src/tests/slice.rs:410-462` (`settlement_does_not_replace_an_unread_revision`): the same skip-without-wake-on-drain path forced that test to call an extra `w.turns(0)` at `:460` after `drain()` to collect the coalesced revision following an early settlement.

### Suggested fix and regression test
- Track a `pending_revision: bool` flag in `State<C>`, set in `publish()` whenever `s.queue.is_empty()` and `!matches!(s.published.revision, Ok(None))` causes `e.take_revision()` to be skipped.
- In `Mailbox::drain` and `Mailbox::take_revision`, when clearing an occupied `s.published.revision` while `s.pending_revision` is `true`, call `self.shared.ready.notify_one()`.
- In the worker loop (`engine/worker/src/lib.rs:161-172`), wake when `!s.queue.is_empty() || (s.pending_revision && matches!(s.published.revision, Ok(None))) || s.stopping`; when woken for `pending_revision` with an empty queue, clear `s.pending_revision` and run `publish(&thread, &mut e, None, &wake)`. This preserves error reporting without loss and also removes the need for a forced barrier after early settlement.
- Add a regression test in `engine/worker/src/tests/slice.rs` (or `tests.rs`) covering an `Err` turn followed by a repairing turn before `drain()`, asserting a wake arrives and delivers the repaired revision without any extra enqueue.

### Siblings checked

engine/worker/src/lib.rs:83-100, engine/worker/src/tests/slice.rs:410-462, engine/interim/src/lib.rs:957-973, engine/shell/src/host.rs:146-157
