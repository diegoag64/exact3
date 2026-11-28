//! The shared validator gives every malformed frame of the refusal corpus
//! its refusal by name and accepts the others, and the corpus the browser
//! ring reads is current.
use crate::*;
#[path = "../../wgpu/tests/fixtures/refusals.rs"]
mod refusals;

/// The corpus as the ring reads it: a line a frame, its refusal's name (or
/// `accepted`), its name and its encoded bytes in hex, tab-separated.
fn corpus() -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for c in refusals::cases() {
        let hex: String = encode(&c.frame)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        writeln!(
            out,
            "{}\t{}\t{hex}",
            c.refusal.unwrap_or("accepted"),
            c.name
        )
        .unwrap();
    }
    out
}

#[test]
fn the_validator_refuses_each_malformed_frame_by_name() {
    let table = ResourceTable::new(1, Capabilities::default());
    let cases = refusals::cases();
    for c in &cases {
        match (validate(&c.frame, &table), c.refusal) {
            (Ok(_), None) => {}
            (Err(e), Some(name)) => assert!(e.reason.starts_with(name), "{}: {e:?}", c.name),
            (got, want) => panic!("{}: {:?} where {want:?} was due", c.name, got.err()),
        }
    }
    let refused = cases.iter().filter(|c| c.refusal.is_some()).count();
    assert!(refused >= 30, "{refused} refused cases");
    eprintln!(
        "{refused} refused and {} accepted frames",
        cases.len() - refused
    );
}

#[test]
fn the_ring_refusal_corpus_is_current() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ring/tests/refusal-cases.hex");
    if std::env::var_os("EXACT_WRITE_REFUSAL_CASES").is_some() {
        std::fs::write(&path, corpus()).unwrap();
    }
    let current = std::fs::read_to_string(&path).unwrap_or_default();
    let fresh = |text: &str| text == corpus();
    assert!(
        fresh(&current),
        "stale ring refusal corpus; fix: run this test with EXACT_WRITE_REFUSAL_CASES=1"
    );
    assert!(!fresh(&current[1..]), "a stale corpus seed passed");
}
