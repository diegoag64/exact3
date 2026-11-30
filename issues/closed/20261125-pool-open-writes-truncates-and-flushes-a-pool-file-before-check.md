# Pool::open writes/truncates and flushes a pool file before check_empty refuses a damaged manifest-less store as CannotRecover

**Status:** Closed
**Systems:** store/web-host (pool) + store/web (open)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Exposed `Manifests::epoch` and gated `Pool::open`'s pre-open `serve` step so manifestless stores with nonempty pool files and reservation manifests opened below their recorded epoch are refused by `open_read` with zero disk edits.
**Severity:** P2
**Related:** LLP 1184 (Check, then act)

Verification: verified by running.

At `9166f412`, when both manifest slots `0` and `1` are empty or torn, `dir.read_manifests` (`store/web-host/src/pool.rs:359`) returns `Manifests(None)`, for which `Manifests::first_log()` (`store/web/src/lib.rs:284-289`) returns `Some(2)`. `Pool::open` (`store/web-host/src/pool.rs:366-386`) then unconditionally invokes `self.serve(true, &mut Asked(debris, &[2]), usize::MAX, |_| Ok(()))` at line 378 *before* calling `dir.open_read(Path::new(""), epoch, Some(read))?` at line 386.

### Reachable trigger
Call `Pool::open` (or `wasm.open` in the browser worker) on a store whose manifest slots `0` and `1` are both empty or torn while:
- file `2` is no longer present in the pool (for example, after an earlier compaction retired file `2`),
- at least one pool slot holds a nonempty numbered file above `1` (for example, `p0` holds file `3` with `length > 4096`), and
- at least one pool slot is `Slot::Empty` or `Slot::Stale`.

### Actual vs. expected
- **Actual:** `self.serve` hands out file `2` via `State::give` (`store/web-host/src/pool.rs:185-211`) before `dir.open_read` runs `check_empty` (`store/web/src/lib.rs:382, 696-703`):
  - If an `Empty` slot is chosen, `Pool::open` writes and flushes a 4,096-byte pool unit for file `2` to disk, then returns `Err(Refusal::CannotRecover("neither manifest identifies the files"))`.
  - If all other slots are occupied and a `Slot::Stale` slot is chosen, `Pool::open` truncates that slot to 0 bytes, flushes it, writes file `2`'s 4,096-byte unit, and flushes it—permanently destroying the prior bytes in the `Stale` slot—before returning `CannotRecover`.
- **Expected:** Per `LLP 1172.026.004.000 §6` ("With two torn slots, open starts a store only if no file numbered above 1 holds a byte, and otherwise reports that it cannot recover. None of these refusals changes a file"), `rules/RULES.md` P13 ("Nothing is committed before the step that can refuse it"), `store/faults/src/explorer.rs:182` (`files.edits() == 0`), and `store/web-host/tests/pool/mod.rs:749-774` (`attempt.disk.crash() == before`), a `CannotRecover` open must leave every file on disk untouched.

### Verification and sibling sweep
Verified by running: built `exact-store-web-host` (`wasm32-unknown-unknown`, `--profile web`) and called `wasm.open(session, 1n)` in Bun with empty slots `0` and `1`:
- Case A (`p0` holds file `3` with 16 logical bytes, `p1..p11` empty): `open` returned tag `10` (`CannotRecover`: `"neither manifest identifies the files"`) *after* executing `write(raw=3, at=0, len=4096)` and `flush(raw=3)`, leaving `p1` with file `2`'s 4,096-byte unit.
- Case B (`p0..p10` hold files `3..13` with 16 logical bytes each, `p11` holds 100 bytes of `0xAA` as `Slot::Stale`): `open` returned tag `10` (`CannotRecover`) *after* executing `truncate(raw=13, 0)`, `flush(raw=13)`, `write(raw=13, at=0, len=4096)`, `flush(raw=13)`, erasing `p11`'s prior contents.

Sibling sites checked:
- `Pool::destroy` (`store/web-host/src/pool.rs:392-401`): safe, calls `dir.destroy_checked` (which runs `check_empty`) before `self.serve`.
- `Pool::open` with a valid reservation manifest (`read.0 == Some((_, state))` where `state.log.is_none()`): normal writers always set `epoch = 0` for reservations and destroy tombstones, though `manifest::decode` (`store/web/src/manifest.rs:111`) admits a non-destroyed reservation with `epoch > 0`; if opened with `epoch < state.epoch`, `Pool::open` would also run `self.serve` before `open_read`'s `check_epoch` (`store/web/src/lib.rs:398`).

### Suggested fix and regression test
Before calling `self.serve` in `Pool::open`, expose from `Manifests` whether a valid manifest was found (and its recorded `epoch`), and when no valid manifest was found, verify from the already-scanned `pool.slots`/`pool.lengths` that no `Slot::Holds(_)` slot has `length > UNIT as u64` (otherwise skip `self.serve` and let `dir.open_read`'s `check_empty` return `CannotRecover` with zero disk edits). Also check `epoch >= recorded_epoch` before `self.serve` when a reservation manifest is present. Add a regression test in `store/web-host/tests/pool/mod.rs` verifying `attempt.disk.crash() == before` on a torn-manifest store holding nonempty file `3` beside both an `Empty` slot and a `Stale` slot.

### Siblings checked

Checked Pool::destroy (store/web-host/src/pool.rs:392-401), which safely runs dir.destroy_checked (including check_empty) before self.serve. Also checked Pool::open for valid reservation manifests with state.log == None (where manifest::decode permits epoch > 0 on non-destroyed reservations before open_read checks check_epoch).
