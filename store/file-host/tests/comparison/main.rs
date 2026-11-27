#![cfg_attr(not(unix), allow(dead_code))]

#[cfg(all(unix, feature = "profile-reads"))]
#[path = "../../examples/store_probe/cache.rs"]
mod cache;
#[cfg(unix)]
include!("shared.rs");

#[cfg(unix)]
fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--ignored") {
        // Cargo shares these arguments with the service row's libtest harnesses.
        if args.iter().any(|arg| arg == "edit-law") {
            workload::run(&["edit-law".into()]);
        }
    } else {
        workload::run(&args);
    }
}

#[cfg(not(unix))]
fn main() {
    eprintln!("numbered file comparison requires Unix positioned I/O");
    std::process::exit(1);
}
