//! Opt-in timings for development publication preparation.
use std::{io::Write, time::Instant};

pub fn start() -> Option<Instant> {
    std::env::var_os("EXACT_WEB_EDIT_TIMING").map(|_| Instant::now())
}

pub fn finish(start: Option<Instant>, stage: &str, work: serde_json::Value) {
    let Some(start) = start else { return };
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
    let path = std::env::var_os("EXACT_WEB_EDIT_TIMING").expect("edit timing path");
    let row = serde_json::json!({
        "stage": stage, "ms": elapsed_ms, "work": work,
        "end": std::time::SystemTime::UNIX_EPOCH.elapsed().expect("system clock").as_secs_f64() * 1000.0,
    });
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .expect("open edit timing output");
    writeln!(file, "{row}").expect("write edit timing row");
}
