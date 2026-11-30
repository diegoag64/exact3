# Device::delete and Pool::release re-run unleased pool cleanup and overwrite pool records on a second call after claim.release()

**Status:** Closed
**Systems:** iOS simulator pool / device lease release / host teardown
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Tracked claim release on Claim, made Pool::release and Device::delete idempotent once the lease is released, and retired Ios::device before removing lease.json.
**Severity:** P2
**Related:** LLP 1184 (The second call)

Verification: verified by reading.

At `9166f412`, iOS simulator teardown can re-enter `Pool::release` after the device's machine lease has already been relinquished, mutating `<row.name>.json` and invoking simulator commands without holding a lease:

1. In `Pool::release` (`session/ios/src/pool.rs:610-637`), `claim.release()?` runs at line `619` before `self.inventory()?` (line `620`) and `self.reaping(...)?` (line `632`). Once line `619` succeeds, another concurrent session can immediately claim `simulator:pool:<id>`, install its app, and save `row.app = Some(other_app), row.idle = 0` to `<row.name>.json`. If `self.inventory()` (pool lock timeout, malformed sibling row, `simctl list` failure) or `self.reaping(...)` for any unrelated idle/expired simulator then fails, `Pool::release` returns `Err`. `Device::delete` (`session/ios/src/pool.rs:907-912`) returns before setting `self.closed = true`, and `Ios::close` (`session/ios/src/lib.rs:556-567`) returns before setting `self.device = None`.
2. Even when `device.delete()` succeeds (`device.closed = true`, lease released), `Ios::close` (`session/ios/src/lib.rs:559-565`) calls `fs::remove_file(&self.lease)?` at line `563` before clearing `self.device = None` at line `565`. A failure removing `lease.json` (including `NotFound`) returns `Err` with `self.device` still `Some(...)`.
3. `Running::end` (`session/src/hosts.rs:1350-1366`) removes `Held` from `self.held`, sends `Record::Close`, and drops `Held` at function exit. `Ios::drop` (`session/ios/src/lib.rs:643-649`) checks `if self.device.is_some()` and calls `self.close()` -> `device.delete()` a second time (and if `self.closed` is still `false` after that fails, `Device::drop` at `pool.rs:914-920` calls `self.delete()` a third time). Because `Device::delete` (`pool.rs:907-912`) does not check `if self.closed { return Ok(()); }` and neither `Device` nor `Pool::release` records that `claim` was already released, the unleased retry re-enters `Pool::release`:
   - On a reusable pooled simulator (`!row.disposable`), `Pool::release` executes `row.idle = now; self.save(row)?;` (`pool.rs:616-617`) with the caller's stale `Row { app: None, alternate: None, container: None, idle: now }`, overwriting `<row.name>.json` owned by a new concurrent lease holder (or recreating `<row.name>.json` for a simulator that was already reaped on the first call when closing the last iOS holder). `Claim::release()` (`session/host/src/lease.rs:188-195`) silently returns `Ok(())` when the lease file is absent or held by a different token. If the new holder crashes after its `row.app` was clobbered to `None`, the next holder skips `Pool::boot`'s erase (`pool.rs:525`) and `Pool::clean`'s uninstall/container/keychain/pasteboard wipe (`pool.rs:283-313`), leaking the prior session's app and data across sessions.
   - On a disposable simulator (`row.disposable == true`, `pool.rs:611-613`), the unleased retry re-runs `simctl list` / `delete` / `forget`.

*(Note: The `self.borrowed` branch at `pool.rs:892-903` is `#[cfg(test)]`-only via `borrow_ready` at `pool.rs:700-739`, and `ensure_uninstalled` -> `uninstall` -> `forget_borrowed_install` at `pool.rs:794-836` already clears `self.row.app` and `self.row.alternate` on the first call, so borrowed devices do not re-uninstall apps on a second call.)*

### Triggering sequence
Close an iOS host (`exact close ios` or `exact close`) when either:
- **(a)** `Pool::release` completes `claim.release()?` (`pool.rs:619`) while a second session claims the simulator, and then `self.inventory()?` or `self.reaping(...)?` (`pool.rs:620-635`) returns `Err`; or
- **(b)** `device.delete()` succeeds (`session/ios/src/lib.rs:559`) and `fs::remove_file(&self.lease)` fails (`session/ios/src/lib.rs:563`, e.g., `lease.json` already removed),
followed immediately by `Running::end` dropping `Ios` (`Ios::drop` -> `Ios::close` -> `Device::delete`).

### Actual vs. expected
- **Actual:** `Ios::drop` (and potentially `Device::drop`) re-runs `Device::delete` -> `Pool::release` after `claim.release()` has already relinquished ownership, overwriting `<row.name>.json` without holding a lease.
- **Expected:** Simulator operations and `<row.name>.json` writes are authorized only while holding the device's registry claim (`session/ios/src/pool.rs:1, 333`; `rules/RULES.md` P12 "One owner per state"). `Device::delete` must be idempotent once the lease is released, and post-release reaping or `lease.json` cleanup failures must not trigger unleased retries.

### Verification and sibling check
Verified by reading `session/ios/src/pool.rs`, `session/ios/src/lib.rs` (checked at `9166f412` via `git show 9166f412:session/ios/src/lib.rs`), `session/src/hosts.rs`, and `session/host/src/lease.rs`.

Sibling hosts checked:
- `Web` (`session/web/src/lib.rs:900, 1142-1157, 1181-1194`): sets `self.closed = true` immediately on `Answered::Closed`, guards `Drop` with `if !self.closed`, and only drops `self.leases` after removing `self.dir` (not vulnerable).
- `Interim` (`session/host/interim/src/lib.rs`): holds no machine resource leases.

### Suggested fix and regression test
- Guard `Device::delete` with `if self.closed { return Ok(()); }`.
- Split `Pool::release` so per-device cleanup + `save` + `claim.release()` mark ownership relinquished (`self.closed = true`, or `claim: Option<Claim>` taken before `claim.release()`) before running best-effort/post-release `inventory()` + `reaping()` of other idle devices, so a reaping error cannot cause a retry to re-run per-device cleanup or `save(row)`.
- In `Ios::close`, take `self.device` (or retire/clear `self.device` once `device.delete()` has released the lease) before `fs::remove_file(&self.lease)`, and ignore `ErrorKind::NotFound` when removing `self.lease` (matching `self.socket` at `session/ios/src/lib.rs:539-542`).
- Add unit tests in `session/ios/src/pool/tests.rs` verifying that: (1) calling release/delete a second time after `claim.release()` succeeds (including when post-release `inventory()`/`reaping()` fails) performs zero writes to `<row.name>.json` and does not overwrite a subsequent holder's `Row`; and (2) `Device::delete` is a no-op when `self.closed` is already `true`.

### Siblings checked

Checked Web host teardown in session/web/src/lib.rs:900, 1142-1157, 1181-1194 (guards Drop with self.closed and drops leases after dir cleanup) and Interim host in session/host/interim/src/lib.rs (holds no machine leases). Also verified pool.rs borrowed branch (pool.rs:794-836, #[cfg(test)]-only) already clears row.app/alternate via forget_borrowed_install.
