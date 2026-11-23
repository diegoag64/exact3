#![allow(unexpected_cfgs)]
#![cfg(any(exact_delivery_refusals, exact_steer_delivery_refusals))]

use exact_game_core::data::refusal::{Argument, Refusal};
use exact_game_math::{Pose, Quat, Vec3};
use exact_game_steer::{blend_priority, follow, seek, Limits, Steer};
use std::panic::{catch_unwind, UnwindSafe};

fn encode(r: &Refusal) -> Vec<u8> {
    let mut out = Vec::new();
    r.write::<()>(|chunk| {
        out.extend_from_slice(chunk);
        Ok(())
    })
    .unwrap();
    out
}

fn check_receipt(
    payload: Result<(), Box<dyn std::any::Any + Send>>,
    expected: &Refusal,
) -> Result<(), String> {
    let err = payload.err().ok_or("missing refusal panic")?;
    let got = err
        .downcast_ref::<Refusal>()
        .ok_or("panic payload is not shared Refusal")?;
    if got != expected {
        return Err(format!(
            "refusal mismatch:\n  got:  {got:?}\n  want: {expected:?}"
        ));
    }
    let got_wire = encode(got);
    let want_wire = encode(expected);
    if got_wire != want_wire {
        return Err("wire bytes differ from expected receipt".into());
    }
    Ok(())
}

fn check_wire(got_wire: &[u8], expected: &Refusal) -> Result<(), String> {
    if got_wire.is_empty() {
        return Err("missing refusal receipt (empty bytes)".into());
    }
    if got_wire != encode(expected).as_slice() {
        return Err("wire bytes differ from expected receipt".into());
    }
    Ok(())
}

fn check(call: impl FnOnce() + UnwindSafe, expected: Refusal) {
    check_receipt(catch_unwind(call), &expected).unwrap();
}

/// Zeroes every argument value byte while keeping marker, code, tags and length intact.
fn zero_argument_bytes(wire: &[u8]) -> Vec<u8> {
    let mut dst = wire[..6].to_vec();
    let mut at = 6;
    while at < wire.len() {
        let tag = wire[at];
        dst.push(tag);
        at += 1;
        match tag {
            1 | 4 | 7 => {
                dst.extend_from_slice(&[0u8; 8]);
                at += 8;
            }
            2 => {
                dst.extend_from_slice(&[0u8; 4]);
                at += 4;
            }
            3 | 6 => {
                let len = u32::from_le_bytes(wire[at..at + 4].try_into().unwrap()) as usize;
                dst.extend_from_slice(&wire[at..at + 4]);
                dst.resize(dst.len() + len, 0);
                at += 4 + len;
            }
            _ => unreachable!("unknown tag {tag}"),
        }
    }
    dst
}

#[test]
fn delivery_refusals_encode_complete_code_and_argument_values() {
    check(
        || {
            let _ = Limits::new(1.0, 1.0, 0);
        },
        Refusal {
            code: "E0340",
            arguments: vec![Argument::Unsigned(0)],
        },
    );
    let lim = Limits::new(1.0, 1.0, 60);
    let bad = Pose {
        translation: Vec3::ZERO,
        rotation: Quat {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: 2.0,
        },
        scale: Vec3::ONE,
    };
    check(
        || {
            let _ = seek(bad, Vec3::X, 0.0, lim);
        },
        Refusal {
            code: "E0344",
            arguments: vec![
                Argument::Text("from"),
                Argument::Float(0.0f32.to_bits()),
                Argument::Float(0.0f32.to_bits()),
                Argument::Float(0.0f32.to_bits()),
                Argument::Float(2.0f32.to_bits()),
            ],
        },
    );
    check(
        || {
            let _ = follow(Pose::IDENTITY, &[], 0, 0.1, 0.1, lim);
        },
        Refusal {
            code: "E0346",
            arguments: vec![],
        },
    );
    // Exact f64 speed and widened limit bits for (f32::MAX, f32::MAX, 0).
    let max_f64 = f64::from(f32::MAX);
    let exact_speed = (max_f64 * max_f64 + max_f64 * max_f64).sqrt();
    assert!(exact_speed.is_finite() && exact_speed > max_f64);
    check(
        || {
            let big = Limits::new(f32::MAX, 1.0, 60);
            let _ = blend_priority(
                Pose::IDENTITY,
                &[Steer::new(
                    Vec3::new(f32::MAX, f32::MAX, 0.0),
                    Quat::IDENTITY,
                )],
                0.0,
                big,
            );
        },
        Refusal {
            code: "E0353",
            arguments: vec![
                Argument::Unsigned(0),
                Argument::Float64(exact_speed.to_bits()),
                Argument::Float64(max_f64.to_bits()),
            ],
        },
    );
}

#[test]
fn seeded_zeroed_arguments_are_refused() {
    let expected = Refusal {
        code: "E0344",
        arguments: vec![
            Argument::Text("from"),
            Argument::Float(0.0f32.to_bits()),
            Argument::Float(0.0f32.to_bits()),
            Argument::Float(0.0f32.to_bits()),
            Argument::Float(2.0f32.to_bits()),
        ],
    };
    let good = encode(&expected);
    let zeroed = zero_argument_bytes(&good);
    assert_eq!(zeroed.len(), good.len());
    assert_eq!(&zeroed[..6], &good[..6]);
    assert!(check_wire(&zeroed, &expected)
        .unwrap_err()
        .contains("wire bytes differ"));
}

#[test]
fn seeded_missing_receipt_is_refused() {
    let expected = Refusal {
        code: "E0340",
        arguments: vec![Argument::Unsigned(0)],
    };
    assert!(check_wire(&[], &expected)
        .unwrap_err()
        .contains("missing refusal receipt"));
    let wrong_payload = catch_unwind(|| std::panic::panic_any(encode(&expected)));
    assert!(check_receipt(wrong_payload, &expected)
        .unwrap_err()
        .contains("not shared Refusal"));
}

#[test]
fn seeded_narrowed_f32_speed_is_refused() {
    let max_f64 = f64::from(f32::MAX);
    let exact_speed = (max_f64 * max_f64 + max_f64 * max_f64).sqrt();
    let expected = Refusal {
        code: "E0353",
        arguments: vec![
            Argument::Unsigned(0),
            Argument::Float64(exact_speed.to_bits()),
            Argument::Float64(max_f64.to_bits()),
        ],
    };
    let narrowed = Refusal {
        code: "E0353",
        arguments: vec![
            Argument::Unsigned(0),
            Argument::Float((exact_speed as f32).to_bits()),
            Argument::Float(f32::MAX.to_bits()),
        ],
    };
    assert!(check_wire(&encode(&narrowed), &expected)
        .unwrap_err()
        .contains("wire bytes differ"));
}
