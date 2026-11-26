#![cfg(unix)]

#[path = "reading/mod.rs"]
mod reading;

#[test]
#[ignore = "run by collection-reading"]
fn controls() {
    reading::controls();
}

#[test]
#[ignore = "run by collection-reading-hourly"]
fn hourly() {
    reading::hourly();
}

#[test]
fn reclaim_on_native_web_store_at_allowance() {
    reading::reclaim_web();
}
