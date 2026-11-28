#![forbid(unsafe_code)]
#[path = "support/intl.rs"]
mod probe;

fn main() {
    probe::check(
        include_bytes!(concat!(env!("OUT_DIR"), "/core-probe.bin")),
        None,
        "undefined",
    );
}
