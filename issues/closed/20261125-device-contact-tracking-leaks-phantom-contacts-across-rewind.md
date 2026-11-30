# Device contact tracking leaks phantom contacts across rewind/resume reconciliation and corrupts multi-view contacts in `Devices::keep`

**Status:** Closed
**Systems:** game/session, game/input (device reconciliation and contact tracking)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Added `Hub::has_contact` and `Hub::let_go_contact`, dropped hub-only contacts silently in `Devices::reconcile`, keyed contact tracking by view in `Devices::keep` and `Held::kept`, and added regression tests in `game/session/tests/reconcile.rs`.
**Severity:** P2
**Related:** LLP 1184 (Implicit state machines)

Verification: verified by running.

At `9166f412`, two defects in `game/session/src/devices.rs` and `game/session/src/devices/data.rs` break pointer contact reconciliation and multi-view contact tracking:

1. **Phantom contacts survive reconciliation (`game/session/src/devices.rs:85-118`, `game/session/src/devices/data.rs:122-130`):** In `Devices::reconcile`, when the hub holds a contact (`to[0] == 1.0`) that the restored world does not hold (`value(false)[0] == 0.0`), the `K::Pointer(p)` arm at `devices.rs:106` only matches `to[0] == 0.0 && !contacts` and falls through to `_ => continue` at line 112 without letting go of the contact in `self.hub` (unlike `K::Pressed | K::Released`, which calls `self.hub.let_go(player, n)` at line 102). Then `self.held.retain(|held| held.kept(hub))` at line 117 keeps `Held::Contact(_)` unconditionally because `Held::kept` (`devices/data.rs:122-130`) hits `_ => true`.
2. **`Devices::keep` ignores `pointer.view` (`game/session/src/devices.rs:160-169`):** `let at = self.held.iter().position(|h| matches!(h, Held::Contact(_)))` matches any held contact regardless of view, diverging from `Hub::contact` (`game/input/src/hub.rs:485-510`), which keys contacts by `(ConnectionId, ptr.view)`. A hover `Move` on view 1 (which `Hub::contact` ignores because view 1 has no active contact) overwrites view 0's `Held::Contact` in `self.held` with view 1's pointer, and an `Up`/`Cancel` on view 1 deletes view 0's `Held::Contact` from `self.held` even though `hub.contacts` still holds `(MOUSE, 0)`.

### Triggering sequences
- **Scenario 1 (rewind before drag):** Install `devices`, `advance(1)`, `hold()`, send `DeviceEvent::Pointer` (`Down` on view 0), `advance(1)`, `rewind()`, `advance(1)`, then send `Pointer(Move)` and `Pointer(Up)` (or `Focus(false)`). (Equivalently, `load()` a save with no contact and `resume()` data carrying `Held::Contact` under matching bindings.)
- **Scenario 2 (multi-view drag):** Install `devices`, attach views 0 and 1, send `Pointer(view 0, Down)`, `advance(1)`, `hold()`, send `Pointer(view 1, Move)` (or `Up`/`Cancel`), then call `rewind()` (or `save()` + `load()` + `resume(held)`).

### Actual vs. expected
- **Actual (Scenario 1):** After `rewind()`, `self.hub.contacts` and `session.held()` still retain the contact on view 0. Subsequent `Pointer(Move)` / `Pointer(Up)` / `Focus(false)` events emit stray `InputEvent { kind: InputKind::Pointer(Move|Up|Cancel) }` into `Sim::input`, mutating `sim.hash()`, setting `session.nudged = true` (so `session.rest(false)` returns `false`), and recording stray pointer events in `inputs_queued` / replays.
- **Actual (Scenario 2):** `Pointer(view 1, Move)` overwrites `session.held()`'s contact to `view: 1`; `rewind()` then restarts the hub with a contact on view 1 instead of view 0, causing `reconcile` to emit `Pointer(view 0, Cancel)` (silently cancelling view 0's live drag) while leaving a phantom `Held::Contact(view 1)` in `session.held()` and `hub.contacts`. `Pointer(view 1, Up)` deletes view 0's `Held::Contact` completely while `(MOUSE, 0)` remains active in `Hub`.
- **Expected:** `game/session/src/devices.rs:84` (*"Nothing is pressed: what only the hub holds, it lets go of"*), `game/session/src/devices.rs:142-143` (*"Keeps what a raw event leaves held, as the hub keeps it"*), and `game/session/tests/reconcile.rs:226-245, 467-498` require hub-only contacts to be dropped silently on reconciliation (emitting nothing on subsequent `Move`/`Up`/`Focus(false)`) and pointer events on another view not to overwrite or erase an active contact's view in `self.held`.

### Verification and siblings checked
Verified by compiling and running a standalone probe against the prebuilt `exact_game_session`, `exact_game_core`, and `exact_game_drift` crates:
- **Scenario 1:** After `rewind()`, `session.held()` still contained `Contact(Pointer { view: 0, phase: Down, .. })`. After `advance(1)` cleared `nudged`, sending `Pointer(view 0, Move)` set `nudged = true`, caused `rest(false) == false`, changed `session.hash()`, and together with `Pointer(view 0, Up)` queued 2 stray `InputKind::Pointer` events in `sim.inputs_queued(0)`.
- **Scenario 2:** After `Pointer(view 0, Down)`, `advance(1)`, `hold()`, and `Pointer(view 1, Move)`, `session.held()` changed to `Contact(Pointer { view: 1, phase: Move, .. })`. Calling `rewind()` emitted `InputKind::Pointer(Pointer { view: 0, phase: Cancel, .. })` and left `Contact(Pointer { view: 1, .. })` in `session.held()`. With `Pointer(view 1, Up)`, `session.held()` dropped `Contact` entirely (`[Bindings(...)]`).

Siblings checked:
- `Devices::reconcile` for actions/axes (`game/session/src/devices.rs:99-105`) and `Held::kept` (`game/session/src/devices/data.rs:122-129`): actions call `self.hub.let_go(player, n)` and `Held::kept` checks `hub.down` / `hub.axis`; contacts are the only control kind missing hub let-go and `kept` checks.
- `Hub::let_go` (`game/input/src/hub.rs:443-456`): only handles bound actions; there is no `Hub::let_go_contact` or `Hub::has_contact` method yet.
- `Devices::read` (`game/session/src/devices.rs:172-177`): already keys `self.pointers` by `pointer.view`.
- `game/native/src/held.rs:119-123, 147-153`: single-view script runner always writes/reads `VIEW.0` and does not participate in multi-view contact tracking.

### Suggested fix and regression test
1. Add `Hub::let_go_contact(&mut self, player: Player, view: u32)` (removing matching `(conn, view)` entries without emitting events) and `Hub::has_contact(&self, id: ConnectionId, view: u32) -> bool` in `game/input/src/hub.rs`.
2. In `Devices::reconcile` (`game/session/src/devices.rs:106-113`), add a `K::Pointer(p)` arm when `to[0] != 0.0` calling `self.hub.let_go_contact(player, p.view); continue;`, and update `Held::kept` (`devices/data.rs:128`) to return `hub.has_contact(MOUSE, p.view)` for `Held::Contact(p)`.
3. In `Devices::keep` (`game/session/src/devices.rs:161-168`), match `Held::Contact(c) if c.view == pointer.view` when updating/removing an active contact (and decide explicitly whether a second `Down` on another view is ignored or tracked alongside `Hub::contact`, consistent with `contacts_two`).
4. Add regression tests in `game/session/tests/reconcile.rs` covering (a) rewind before a pointer drag followed by `Move`/`Up`/`Focus(false)` emitting zero events and leaving `held()` empty and `rest(false) == true`, and (b) a drag in view 0 followed by `Move` and `Up` in view 1 preserving view 0's contact across `rewind()`.

### Siblings checked

Checked action/axis reconciliation in Devices::reconcile and Held::kept (only contacts lack hub let_go and kept checks), Hub::let_go and Hub::contact (keyed by (ConnectionId, view), no contact let_go/query method), Devices::read (already keyed by view), and game/native/src/held.rs (single-view script format).
