#![cfg_attr(not(unix), allow(dead_code))]

#[cfg(all(unix, feature = "profile-reads"))]
#[path = "../../examples/store_probe/cache.rs"]
mod cache;
#[cfg(unix)]
include!("shared.rs");

#[cfg(unix)]
fn main() {
    workload::run();
}

#[cfg(not(unix))]
fn main() {
    eprintln!("numbered file comparison requires Unix positioned I/O");
    std::process::exit(1);
}
