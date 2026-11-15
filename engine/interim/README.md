# exact-engine-interim

**Interim.** This crate implements `exact-engine-api`'s `Engine` over the copied runner
(`runner/`), so the pieces that stand on the interface (the web runtime, the Apple applier, the
loader and the session) start before the engine they will run against exists. The shell (LLP 1177
§5, M1 item 2) retires it: the shell implements the same trait, passes the same slice
(`apps/notes/slice.toml`), and this crate is deleted in the change that lands it. Only this crate
depends on `exact-runner`.

What it does not do, and the slice records as awaited:

- publish a scene revision for anything but one text node (`scene/src/lib.rs`);
- give a write its assignment's source range (`runner/src/vm.rs`);
- give a declaration's range beyond its first line;
- set a design token (the design's writer is private to the compiler's command).

How it answers:

- A turn is a cold boot (the first `open`), a later `open` (the router's `go`), one posted event,
  or one delivery. Writes are the state slots whose values differ after the turn.
- Work is the runner's requests after each turn; a ticket is cancelled when the runner stops
  holding it. A capability carries one session, generation 1 and owner 0: the runner has no
  owners or generations to give it.
- The synchronous questions drain the posted queue first, then read the runner's tree. A Back
  with nowhere to go is accepted and changes nothing; `run` answers `Idle` only for an empty queue.
- A revision is pending when the kernel's epoch has moved since the last take; the epoch moves
  only on a commit that changed something, so a turn that changes nothing publishes none.

Acceptance: `cargo test -p exact-engine-interim --test notes_slice`.
