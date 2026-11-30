# SqliteDirectory::open tries to open and fsync every ancestor up to filesystem root, failing new store creation on Windows and restricted/sandboxed POSIX paths

**Status:** Closed
**Systems:** store/sqlite (native)
**Author:** audit
**Date:** 2026-11-25
**Resolution:** Stopped the ancestor directory sync climb in `SqliteDirectory::open` upon encountering `PermissionDenied` on pre-existing restricted ancestors while keeping `sync_directory(dir)` strict.
**Severity:** P2
**Related:** LLP 1184 (Trust boundaries)

Verification: verified by running.

At `9166f412`, `open()` in `store/sqlite/src/native.rs:94, 108-115` calls `fs::create_dir_all(dir)` without recording which directories it created and then, whenever `store.sqlite` does not yet exist (`!exists`), syncs every ancestor directory all the way to the filesystem root (`/` or `C:\`):

```rust
let absolute = std::path::absolute(dir).map_err(io_refusal)?;
for parent in absolute.ancestors().skip(1) {
    sync_directory(parent)?;
    stage("parent synced");
}
```

`sync_directory` (`store/sqlite/src/native.rs:218-231`) opens each directory with `File::open(dir)` (`O_RDONLY`) on `#[cfg(not(windows))]` and with `OpenOptions::new().write(true).custom_flags(0x0200_0000).open(dir)` (`GENERIC_WRITE | FILE_FLAG_BACKUP_SEMANTICS`) on `#[cfg(windows)]`, turning any open or sync error into `Refusal::HostFailure`.

### Reachable trigger
Call `SqliteDirectory.open(dir, epoch)` for any new store (whether `dir` needs to be created or already exists as an empty directory):
- On POSIX, under any path containing an execute-only (`0711`/`0111`) or sandbox-restricted pre-existing ancestor (such as Android `/data/user/0/<pkg>/files/store` where `/data/user/0` is mode `0711`, iOS/macOS App Sandbox containers, or restricted `/home` layouts).
- On Windows, under any user path such as `C:\Users\<user>\AppData\Local\...\store` as a standard (non-elevated) user, where `C:\Users` and `C:\` deny `GENERIC_WRITE`.

### Actual vs. expected
- **Actual:** `open()` fails with `Refusal::HostFailure("Permission denied ...")` on `File::open(parent)` (POSIX `EACCES`/`EPERM`) or `OpenOptions::open(parent)` (Windows `ERROR_ACCESS_DENIED`), even though `dir` itself is writable and the store's own files can be created and synced.
- **Expected:** Per `LLP 1172.026.004 §4` ("The directories `open` creates are synced into their parents, so a strict commit cannot outlive the path to its store") and sibling `data/src/secrets.rs:234-260` (`sync_directory_chain`), `open()` must sync `dir` and newly created directories into their parents without failing when pre-existing OS-owned ancestors above `dir` deny directory read/write handles.

### Verification and sibling sweep
Verified by running (POSIX) and by reading (Windows): ran a standalone Rust binary linked against `exact-store-sqlite` on macOS creating a store inside `exec_only/app_data/store` where `exec_only` has mode `0o111` (traverse-only). Both a new `store` path and a pre-existing empty `store_existing` directory returned `Err(Refusal::HostFailure("Permission denied (os error 13)"))`; restoring `exec_only` to `0o755` allowed `SqliteDirectory.open` to succeed. On Windows, verified by reading `store/sqlite/src/native.rs:110-114, 221-228` that `absolute.ancestors().skip(1)` opens `C:\Users` and `C:\` with `write(true)` (`GENERIC_WRITE`) and propagates `PermissionDenied`.

Sibling sites checked: searched all `sync_all` and `ancestors()` calls across the workspace.
- `data/src/secrets.rs:234-260` (`sync_directory_chain`): explicitly ignores `PermissionDenied` on `ancestor != directory` on Unix (citing Android `/data/user/0`) and skips ancestor directory sync on non-Unix.
- `data/src/secrets.rs:188-232` (`ensure_directory`): tracks `absent` directories before `create_dir_all` and syncs only those and their immediate parents.
- `data/src/documents/kept.rs:288`, `filesystem/src/directory.rs:287`, `filesystem/src/directory_windows.rs:418`: sync only the target directory or file, never walking `ancestors()` to root.

### Suggested fix and regression test
Sync `dir` strictly (`sync_directory(dir)?`), and when syncing ancestors above `dir`, stop or ignore `io::ErrorKind::PermissionDenied` once reaching pre-existing OS ancestors (matching `data/src/secrets.rs:249-251`), or track which directories `open` created before `create_dir_all` and ignore `PermissionDenied` on pre-existing ancestors above the created subtree (especially on Windows where `GENERIC_WRITE` is denied on `C:\Users` and `C:\`). Add a Unix regression test in `store/sqlite/src/native/tests.rs` opening a new store beneath a `0o111` ancestor directory (and keep checking that newly created nested directories are synced).

### Siblings checked

Checked all directory sync sites via sync_all/ancestors grep: data/src/secrets.rs:234-260 (already skips PermissionDenied for ancestor != directory on Unix and skips on Windows), data/src/secrets.rs:188-232 (syncs only newly created directories and immediate parent), data/src/documents/kept.rs:288, filesystem/src/directory.rs:287, filesystem/src/directory_windows.rs:418. store/sqlite/src/native.rs:110-114 is the only site walking ancestors() to root with hard error propagation.
