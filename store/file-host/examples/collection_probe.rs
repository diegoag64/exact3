//! Collection edits through one engine on native and SQLite byte stores.
//!
//! collection-probe DIRECTORY pace BACKEND SHAPE LAYOUT SESSION ROWS EDIT WIDTH INTERVAL_MS [REPLIES]
//! collection-probe DIRECTORY read|sync BACKEND SHAPE LAYOUT SESSION ROWS
//!
//! Backend is native or sqlite. Shape is small, large or mixed. Layout inline keeps the body in
//! the row's record; apart stores it under its own key. Rows is 3000 or 24000.
//! Edit is field, body, resize or same. Width is 100, or 1 or 10 for field.
//! Interval 0 closes the loop (300 replies by default). Fixed arrivals at 200, 100 or 50 ms
//! default to 200 replies. Use a distinct session for each history and alternate backends.
//!
//! JSON Lines use the store probe's kind, backend, shape, session, phase and edits prefix,
//! then rows and the phase's fields. See `--help` for the command lines.
//!
//! - `isolated-W-schedule` names width and period. `isolated-W-batch` gives each reply
//!   from scheduled arrival, the put keys and values handed to the store (once per apply),
//!   and the actual I/O. `prepare_io` covers reads before the first offer, and
//!   `offer_io` includes that preparation and all commit attempts. `isolated-W-summary`
//!   sums the batches and gives idle-period I/O separately. `isolated-W-rank` copies the
//!   batches at reply latency p50, p95, p99 and maximum.
//! - `isolated-W-service` and `isolated-W-between-service` use the same increasing
//!   `worker_call` sequence. The inclusive first and last worker calls on a batch include
//!   calls still in flight at arrival, work ahead of a queued batch and its own commit.
//!   Native maintenance keeps the byte-store probe's job and step names. SQLite reports
//!   each commit attempt and checkpoint. The final drain has separate `edit-rest` records.
//! - `open-*` separates reopen I/O from `cold-*` (the first read on that handle) and
//!   `warm-*` (an immediate repeat). Filesystem cache residency is uncontrolled. The
//!   point lookup takes a full row, and the window includes the engine's normal run-ahead.
//! - `first-sync-*` covers captured, token-advancing page replacements, the final strict
//!   barrier, and rest. The summary includes them all.
//!
//! Times are nanoseconds. Counters come from the native file port or the SQLite VFS.
//! Reopen sets up a clean handle before each cold read. The byte counts exclude store
//! creation, final close and temporary-directory cleanup.

#[cfg(unix)]
include!("collection_probe/support.rs");
#[cfg(unix)]
#[path = "../../collection/probe/drive.rs"]
mod drive;

#[cfg(all(unix, not(test)))]
fn main() {
    drive::run();
}

#[cfg(not(unix))]
fn main() {
    panic!("the collection probe requires Unix positioned I/O");
}
