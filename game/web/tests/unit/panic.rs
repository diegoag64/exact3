use super::*;
use exact_game_core::data::refusal::{Argument, Refusal};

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

#[test]
fn f64_argument_encodes_exact_bits_with_tag_7() {
    let max_f64 = f64::from(f32::MAX);
    let speed = (max_f64 * max_f64 * 2.0).sqrt();
    let refusal = Refusal {
        code: "E0353",
        arguments: vec![
            Argument::Unsigned(0),
            Argument::Float64(speed.to_bits()),
            Argument::Float64(max_f64.to_bits()),
        ],
    };
    let mut receipt = Receipt::new();
    receipt.write_refusal(&refusal);
    let bytes = &receipt.bytes[..receipt.len];
    assert_eq!(bytes[0], 0);
    assert_eq!(&bytes[1..6], b"E0353");
    assert_eq!(bytes[15], 7);
    assert_eq!(&bytes[16..24], &speed.to_le_bytes());
    assert_eq!(bytes[24], 7);
    assert_eq!(&bytes[25..33], &max_f64.to_le_bytes());
}

#[test]
fn seeded_hook_dropping_unknown_payload_falls_back_to_e0001() {
    fn handle_payload(payload: &dyn std::any::Any, drop_refusal: bool) -> Vec<u8> {
        let mut receipt = Receipt::new();
        if !drop_refusal {
            if let Some(refused) = payload.downcast_ref::<Refusal>() {
                receipt.write_refusal(refused);
                return receipt.bytes[..receipt.len].to_vec();
            }
        }
        let _ = receipt.write_str("E0001");
        receipt.bytes[..receipt.len].to_vec()
    }
    let refusal = Refusal {
        code: "E0340",
        arguments: vec![Argument::Unsigned(0)],
    };
    let kept = handle_payload(&refusal, false);
    assert_eq!(&kept[..6], b"\0E0340");
    // Seed 1: hook drops Refusal (simulates broken hook on stable).
    assert_eq!(handle_payload(&refusal, true), b"E0001");
    // Seed 2: crate raises Vec<u8> instead of shared Refusal.
    assert_eq!(handle_payload(&kept, false), b"E0001");
}
