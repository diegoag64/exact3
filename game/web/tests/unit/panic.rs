use super::*;
use exact_game_render_core::refusal::{Argument, Refusal};

const EXPECTED_CUT: &str = "; message cut at 1,024 bytes; fix: see the console for the whole text";

fn check_truncated(output: &str) -> Result<(), String> {
    if output.len() > 1024 {
        return Err(format!("receipt exceeded 1024 bytes: {}", output.len()));
    }
    if !output.ends_with(EXPECTED_CUT) {
        return Err(format!("receipt lost truncation marker: {output:?}"));
    }
    Ok(())
}

fn check_typed_overflow(bytes: &[u8]) -> Result<(), String> {
    let text = std::str::from_utf8(bytes).map_err(|e| format!("non-utf8 overflow code: {e}"))?;
    if text != "E0002" {
        return Err(format!("expected overflow code E0002, got {text:?}"));
    }
    Ok(())
}

#[test]
fn receipt_keeps_short_messages_and_marks_truncation_at_utf8_boundary() {
    let mut exact = Receipt::new();
    let full = "a".repeat(1024);
    write!(exact, "{full}").unwrap();
    assert_eq!(
        std::str::from_utf8(&exact.bytes[..exact.len]).unwrap(),
        full
    );

    let mut receipt = Receipt::new();
    write!(receipt, "{}λ", "λ".repeat(600)).unwrap();
    let output = std::str::from_utf8(&receipt.bytes[..receipt.len]).unwrap();
    check_truncated(output).unwrap();
    assert!(output.starts_with("λλλ"));

    // Multi-chunk write whose second chunk crosses 1,024 bytes trims the first chunk at UTF-8.
    let mut multi = Receipt::new();
    write!(multi, "{}", "λ".repeat(500)).unwrap();
    write!(multi, "tail-that-pushes-over-the-1024-byte-limit").unwrap();
    write!(multi, "ignored-after-cut").unwrap();
    let output = std::str::from_utf8(&multi.bytes[..multi.len]).unwrap();
    check_truncated(output).unwrap();
    assert!(!output.contains("ignored-after-cut"));
}

#[test]
fn typed_refusal_fits_or_reports_overflow_code_distinct_from_e0001() {
    let short = Refusal {
        code: "E0205",
        arguments: vec![Argument::Float((-1e-30f32).to_bits())],
    };
    let mut receipt = Receipt::new();
    receipt.write_refusal(&short);
    assert_eq!(receipt.bytes[0], 0);
    assert_eq!(&receipt.bytes[1..6], b"E0205");

    let oversized = Refusal {
        code: "E0246",
        arguments: vec![Argument::Owned("x".repeat(1100))],
    };
    receipt.write_refusal(&oversized);
    check_typed_overflow(&receipt.bytes[..receipt.len]).unwrap();
}

#[test]
fn seeded_silent_truncation_is_refused() {
    let silent = "λ".repeat(512);
    assert!(check_truncated(&silent)
        .unwrap_err()
        .contains("truncation marker"));
}

#[test]
fn seeded_e0001_fallback_for_typed_overflow_is_refused() {
    assert!(check_typed_overflow(b"E0001")
        .unwrap_err()
        .contains("expected overflow code E0002"));
}
