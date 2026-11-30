# deps_files checks dependency file count before acquiring .cargo-build-lock and unlinks deps unconditionally under the lock

**Status:** Closed
**Systems:** loop (exact-loop, scripts/gate, scripts/hourly, scripts/gate measure)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Re-counted `<profile>/deps` after acquiring `.cargo-build-lock` in `deps_files`, removed the directory only when the locked count still exceeds `limit`, treated `ErrorKind::NotFound` as already pruned, and updated the returned count from the locked state.
**Severity:** P2
**Related:** LLP 1184 (Check, then act)

Verification: verified by running.

At `9166f412`, `deps_files` (`loop/src/gate.rs:952-973`) counts entries in `<build>/<profile>/deps` at lines 958-959 before opening and acquiring `<profile>/.cargo-build-lock` at lines 965-966, and then calls `fs::remove_dir_all(&deps)` unconditionally at lines 967-968 without re-checking whether `deps` still exists or still exceeds `limit`.

**Trigger:** Two concurrent invocations sharing a Cargo build directory (`scripts/gate`, `scripts/hourly`, `scripts/gate measure`, or separate worktrees sharing `CARGO_TARGET_DIR`) when `<build>/<profile>/deps` exceeds `BUILD_FILES` (40,000). Neither `scripts/gate` (`loop/src/gate.rs:662-673`) nor `scripts/gate measure` (`loop/src/measure.rs:51-55`) holds an outer lock on `units.build`, and `scripts/hourly` holds only per-worktree `exact-hourly.lock` (`loop/src/hourly/storage.rs:33`).

**Actual vs. expected:**
- If Process A removes `deps/` before Process B acquires `.cargo-build-lock`, Process B's `fs::remove_dir_all(&deps)` fails with `ErrorKind::NotFound` and returns `Err("prune-refused: <profile>/.cargo-build-lock: cannot remove <profile>/deps: No such file or directory ...")`. In `loop/src/hourly.rs:369-373` and `loop/src/measure.rs:51-55`, `?` propagates this error and aborts the command with exit status 1; in `loop/src/gate.rs:663-672`, it emits a spurious `build-directory` entry in `verdict.skipped`.
- If Process A prunes `deps/` and Cargo runs under `.cargo-build-lock` to populate a fresh, small `deps/` directory before Process B acquires the lock, Process B unconditionally deletes the freshly built `deps/` even though its entry count is below `limit`.
- Expected (per `loop/src/gate.rs:949-950` and sibling `private_index` at `loop/src/gate.rs:1066-1093`): re-count `<profile>/deps` after acquiring `.cargo-build-lock`, remove `deps` only if the locked count still exceeds `limit`, and treat `ErrorKind::NotFound` on `remove_dir_all` as already pruned.

**Verification and siblings:** Verified by running the compiled `exact-loop gate measure row --check` binary in an isolated temporary repository with 40,001 entries in `target/debug/deps` while holding `target/debug/.cargo-build-lock`:
1. Removing `target/debug/deps` before releasing the lock caused `exact-loop gate measure` to exit 1 with `prune-refused: debug/.cargo-build-lock: cannot remove debug/deps: No such file or directory (os error 2)`.
2. Replacing `target/debug/deps` with a single fresh file before releasing the lock caused `exact-loop gate measure` to delete the freshly recreated `target/debug/deps` and its file.

Sibling lock-and-delete helpers checked: `private_index` (`loop/src/gate.rs:1061-1099`) acquires its `sweep` lock before `read_dir` and ignores `ErrorKind::NotFound` on `remove_dir_all`; `save_failure` (`loop/src/gate.rs:309-337`) acquires `.lock` before `read_dir` and `remove_file`; `queue::integration` (`loop/src/queue.rs:583-599`) runs only under `Lease::acquire` (`exact3-queue.lock`); `hourly::storage::prune_with` (`loop/src/hourly/storage.rs:212-279`) runs under `exact-hourly.lock`. None share this defect.

**Fix and regression test:** Keep the fast-path `count > limit` check before locking, then after `lock_until(&lock, deadline)` re-count `deps` under the lock (`let count = ...`), call `fs::remove_dir_all(&deps)` only if `count > limit`, ignore `ErrorKind::NotFound`, and update `fullest` from the locked count (or `0` when pruned). Add tests in `loop/src/tests/build_directory.rs` that hold `.cargo-build-lock` across the initial scan, then (a) remove `deps/` before unlocking (expect `Ok`) and (b) replace `deps/` with fewer than `limit` files before unlocking (expect `Ok` and the fresh files preserved).

### Siblings checked

loop/src/gate.rs:1061-1099 (private_index), loop/src/gate.rs:309-337 (save_failure), loop/src/queue.rs:583-599 (integration), loop/src/hourly/storage.rs:212-279 (prune_with)
