#![forbid(unsafe_code)]
#[path = "support/intl.rs"]
mod probe;

fn main() {
    probe::check(
        include_bytes!(concat!(env!("OUT_DIR"), "/intl-probe.bin")),
        Some(&exact_js_intl::EN_AND_GB),
        "object",
    );
}
