# Abandoned merge file with failed pool hand-out permanently leaks a pool slot in the zero-margin 12-file pool

**Status:** Closed
**Systems:** store/web-host (pool) + store/web (maintenance)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Reclaimed abandoned in-progress `Slot::Chosen` and `Slot::Written` hand-outs via `State::owed` and `State::take_back` whenever their file number is no longer in `needed`, emptying and flushing the slot for reuse.
**Severity:** P2
**Related:** LLP 1184 (Halfway failure)

Verification: verified by running.

At `9166f412`, `State::give` (`store/web-host/src/pool.rs:185-211`) records a slot as `Slot::Chosen(number)` before `raw.write` (line 190) and `Slot::Written(number)` with `self.lengths[slot] = UNIT as u64` before `raw.flush` (lines 193-194, 207). If a merge output file `N` fails either `write` or `flush` during `Pool::serve` and `WebStore::abandon` (`store/web/src/maintenance.rs:858-864`) later drops `self.merge`, slot `k` is permanently stranded for the rest of the session:

- `State::owed` (`store/web-host/src/pool.rs:216`) and `State::take_back` (`store/web-host/src/pool.rs:253`) only match `Slot::Holds(number)`, so `N` in `requests.finished` is never taken back.
- `State::choice` (`store/web-host/src/pool.rs:173-178`) only picks `Slot::Written(M)` / `Slot::Chosen(M)` for the newly requested file number `M`, or `Slot::Empty` / `Slot::Stale`, so slot `k` is never reused for any other file number.
- `State::place` (`store/web-host/src/pool.rs:155-159`) only matches `Slot::Holds(file)`, causing `WebStore::prune_finished` (`store/web/src/maintenance.rs:659`) to observe `NotFound` and drop `N` from `requests.finished` while slot `k` remains occupied.

### Reachable trigger
1. Open a store with runs owing a merge (for example, three level-0 runs and a nonempty live log below `freeze_bytes`). `open` runs with `steps = 0` (`store/web-host/src/session.rs:180`), so ahead file `N` is not yet handed out.
2. Call `maintain`. `WebStore::begin` (`store/web/src/maintenance.rs:542, 875-899`) creates `self.merge` on file `N` and puts `N` first in `requests.needed`. Inside the same `maintain` call, `session.serve` (`store/web-host/src/session.rs:290`) calls `State::give(N, k)`. Inject a transient `NoSpace` or host I/O error on `raw.write` (leaving `Slot::Chosen(N)`) or `raw.flush` (leaving `Slot::Written(N)` with 4,096 bytes). `Store::maintain` already returned `Ok`, so `WebStore::stopped` remains `None` and the handle stays open.
3. Submit a commit that exceeds the allowance (`store/web/src/space.rs:249-254`), returning `Refusal::Busy` and setting `self.pressed = true`. Because the commit was refused, `session.serve(false, ...)` (`store/web-host/src/pool.rs:328`) takes no pool step.
4. Call `maintain` after space returns. `Store::maintain` runs before `session.serve`, sees `self.pressed == true`, and calls `WebStore::abandon` (`store/web/src/maintenance.rs:527` or `929`), removing `N` from `requests.needed` and pushing `N` onto `requests.finished`. `session.serve` then skips `N` and allocates a different slot for `N + 1`.

### Actual vs. expected
- **Actual:** Slot `k` is never truncated, flushed, or reused for the rest of the session (and if `raw.flush` failed, its 4,096-byte unit stays on disk and in `lengths[k]`). Because `FILES = 12` has zero margin (`store/web-host/src/pool.rs:10-12`: 2 logs + 6 runs + 2 job outputs + 2 ahead), losing even 1 slot causes `pool.owed()` to return `Refusal::Busy` whenever 11 files are live and the 12th is needed—stopping background maintenance (`store/web-host/src/debt.rs:325`, `store/web-host/session.mjs:245`) and forcing synchronous quota rereads (`store/web-host/session.mjs:179, 194-198`). Losing enough slots to starve a needed output or log permanently deadlocks maintenance and commits with `Busy` until close and reopen.
- **Expected:** Per `store/web-host/INTERFACE.md` ("The files", "One pool step in a reply") and `LLP 1172.026.004.000 §1`, once follow-up steps run, the pool holds only the files named by the manifest and currently requested by the store, and take-backs free slots for reuse.

### Verification and sibling sweep
Verified by running: built `exact-store-web-host` (`wasm32-unknown-unknown`, `--profile web`) and executed the trigger sequence in Bun against the compiled Wasm module for both `write` (`Slot::Chosen`) and `flush` (`Slot::Written`) `NoSpace` (-3) failures on merge output `file#9` in slot `p4`. After abandoning `file#9`, running `maintain` to idle, and completing 15 additional freeze/flush cycles, slot `p4` received zero further operations (and retained `file#9`'s 4,096-byte unit in the `flush` case). Repeating the same single leak in a 6-slot pool with 4 live files permanently deadlocked `maintain` with `served() == 5 (Busy)`.

Sibling sites checked: audited all `self.slots` transitions in `store/web-host/src/pool.rs` (`read`, `give`, `take_back`, `open`, `destroy`, `present`) and every site in `store/web/src/` that drops a file from `requests.needed`. `publish_run` only drops outputs that have been written and flushed (already `Slot::Holds`); `open_read` clears `requests.needed` only on a stopped handle before any `serve`; `Pool::destroy` only runs take-backs. `WebStore::abandon` is the only path that drops an unhanded-out `needed` file.

### Suggested fix and regression test
In `store/web-host/src/pool.rs`, make `State::owed` and `State::take_back` match abandoned in-progress hand-outs: treat any `Slot::Chosen(n)` or `Slot::Written(n)` where `n` is in `asked.finished()` or no longer in `asked.needed()` as a finished file to take back via `cut(slot)`, `raw.flush(file)`, and reset to `(Slot::Empty, 0)`. Add a pool test in `store/web-host/tests/pool/` that injects a `NoSpace` failure on `write` and on `flush` during a merge output hand-out, triggers `abandon`, drains `maintain` to idle, and asserts all non-live slots return to `Empty` with length 0 and can be reused.

### Siblings checked

Checked all slot state transitions in store/web-host/src/pool.rs (read, give, take_back, open, destroy, present) and all requests.needed mutations in store/web/src/maintenance.rs and store/web/src/lib.rs (publish_run, open_read, abandon). No other path drops an unhanded-out needed file while keeping the session alive.
