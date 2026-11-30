# Concurrent carrier builds collide on shared manifest files, carrier.new, and target/debug/exact-carrier, corrupting or mis-caching the permanent carrier binary

**Status:** Closed
**Systems:** engine/carrier (on-demand data-crate and drawing-worker build cache)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Serialized carrier cache builds under a shared `build.lock` file with a locked cache re-check and per-attempt unique staging paths before atomic rename.
**Severity:** P2
**Related:** LLP 1184 (Wrong scope / Halfway failure)

Verification: verified by reading.

At `9166f412`, `build()` in `engine/carrier/src/build.rs:22-102` (backing both `built` and `built_drawing`) performs no file locking and uses fixed shared paths under `<app>/.exact/carrier` (or `.exact/drawing`):

- `engine/carrier/src/build.rs:31-40`: derives shared `root`, `dir = root.join(format!("{digest:016x}"))`, and `exe = dir.join("carrier")`, returning early if `exe.is_file()`.
- `engine/carrier/src/build.rs:43-72`: writes `Cargo.toml`, `main.rs`, `Cargo.lock`, and `rust-toolchain.toml` directly into `dir` with non-atomic `std::fs::write`.
- `engine/carrier/src/build.rs:56,73-86`: compiles every digest into the shared `target = root.join("target")` under the fixed binary name `[[bin]] name = "exact-carrier"`.
- `engine/carrier/src/build.rs:97-101`: copies `target.join("debug/exact-carrier")` to the fixed path `fresh = dir.join("carrier.new")` and renames `fresh` to `exe`.

None of the callers (`session/src/carried.rs:23`, `apple/tool/src/build/resident.rs:39`, `apple/tool/src/selection.rs:53,56`) hold an external lock around these calls.

### Triggering sequence
1. **Same digest:** two sessions, resident preflights, or parallel test runs call `exact_engine_carrier::built(app)` or `built_drawing(app)` concurrently against an uncached app directory. Both observe `!exe.is_file()`:
   - The second caller truncates `dir/{Cargo.toml,main.rs,Cargo.lock,rust-toolchain.toml}` via `std::fs::write` while the first caller's `cargo build` reads them.
   - After `cargo build`, both write to the identical path `dir/carrier.new`. If caller B starts `std::fs::copy(..., &fresh)` (`O_TRUNC` + partial write) right before caller A executes `std::fs::rename(&fresh, &exe)`, caller A atomically installs a truncated/corrupt file at `dir/carrier` (which `:38` permanently treats as a valid cache hit) and caller B fails on `rename` with `ENOENT`.
2. **Different digests:** two concurrent callers build different digests against the same `root` (e.g., two different executables producing different `current_exe()` metadata at `:24-30`, or a concurrent edit to `app/data`). Both compile into `root/target/debug/exact-carrier`. Once Cargo releases its target lock at the end of caller A's `cargo build` and before caller A completes `std::fs::copy(target.join("debug/exact-carrier"), &fresh)` at `:99`, caller B's `cargo build` can overwrite or mid-link `root/target/debug/exact-carrier`, causing caller A to cache caller B's binary (or a partial binary) permanently under digest A's `dir/carrier`.

### Actual vs. expected
- **Actual:** concurrent carrier builds can fail with spuriously truncated manifest/rename errors or permanently poison `<digest>/carrier` with a truncated or mismatched binary.
- **Expected:** per `rules/RULES.md` P12 (concurrent sessions are isolated), `engine/carrier/src/build.rs:1-3,97` (digest-keyed cache with atomic replacement), and sibling build caches in this repository, concurrent builds must serialize target extraction and isolate per-invocation staging paths so no partial or wrong-digest binary can be installed at `exe`.

### Verification and sibling check
Verified by reading `engine/carrier/src/build.rs:22-102` and all callers (`session/src/carried.rs:23`, `apple/tool/src/build/resident.rs:39`, `apple/tool/src/selection.rs:51-57`).

Sibling build caches checked:
- `apple/tool/src/build/canvas.rs:123-149` explicitly locks `target_dir/archive.lock` across `cargo build` and `fs::copy` with the comment `"Cargo releases its target lock before the caller can copy the named archive."`
- `apple/tool/src/build/catalogue_store.rs:54-58,102-138,283-291` locks stripe and store lock files via safe `std::fs::File::lock()`.
- `apple/tool/src/build/prebuilt.rs:571-653` locks `host.with_extension("lock")` via `File::try_lock()` and re-checks cache existence under the lock.
- `toolchain/src/cache.rs:13-17,227-248` uses `File::lock()` and unique per-attempt staging directories.
- `session/host/src/lease.rs:140-169` holds its registry lock across `.next` write and rename.
- `session/host/src/stage.rs:24-27` writes a fixed `.next` path, but is scoped to a single session's stage snapshot rather than a shared cross-session build cache.

### Suggested fix and regression test
- Create `root` and acquire an exclusive lock on `root.join("build.lock")` using safe `std::fs::File::lock()` (preserving `#![forbid(unsafe_code)]` in `engine/carrier/src/lib.rs:9`), then re-check `if exe.is_file() { return Ok(exe); }` while holding the lock before writing manifest files, running `cargo build`, copying, and renaming.
- Copy `target/debug/exact-carrier` to a unique temporary filename in `dir` (cleaning it up on failure) before `std::fs::rename(&fresh, &exe)`.
- Add a concurrency test in `engine/carrier` spawning simultaneous `built` / `built_drawing` invocations on a fixture app (both identical digest and differing digests) and verifying every caller returns a valid, runnable binary matching its digest.

### Siblings checked

apple/tool/src/build/canvas.rs:123-149, apple/tool/src/build/catalogue_store.rs:54-58,283-291, apple/tool/src/build/prebuilt.rs:571-653, toolchain/src/cache.rs:13-17,227-248, session/host/src/lease.rs:140-169, session/host/src/stage.rs:24-27
