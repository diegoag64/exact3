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
