#![cfg_attr(not(unix), allow(dead_code))]

#[cfg(unix)]
#[path = "../../../collection/tests/file_host/reading.rs"]
mod collection;
#[cfg(unix)]
#[path = "../../../collection/tests/model/counted.rs"]
#[allow(dead_code)]
mod counted;
#[cfg(unix)]
#[path = "../../../collection/tests/model/fixture.rs"]
#[allow(dead_code)]
mod fixture;
#[cfg(unix)]
mod ratios;
#[cfg(unix)]
#[allow(dead_code)]
mod vfs;
#[cfg(unix)]
mod workload;

#[cfg(unix)]
use exact_store_file_host::Io as FileIo;

// The shared SQLite meter is also used by the collection storage reading.
#[cfg(unix)]
#[allow(dead_code)]
#[derive(Default, Clone, Copy)]
struct Io {
    calls: u64,
    bytes: u64,
    wal_calls: u64,
    wal_bytes: u64,
}

#[cfg(unix)]
fn milliseconds(start: std::time::Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1_000.0
}

#[cfg(unix)]
fn main() {
    workload::run();
}

#[cfg(not(unix))]
fn main() {
    eprintln!("numbered file comparison requires Unix positioned I/O");
    std::process::exit(1);
}
