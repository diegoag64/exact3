use super::*;
use std::panic::{catch_unwind, UnwindSafe};
fn data(call: impl FnOnce() + UnwindSafe, code: &str, args: Vec<Argument>) -> Result<(), String> {
    let payload = catch_unwind(call).expect_err("a refusal");
    let got = payload
        .downcast::<Refusal>()
        .map_err(|_| "a sentence instead of data")?;
    if got.code != code || got.arguments != args {
        return Err(format!("refusal arguments: {got:?}"));
    }
    Ok(())
}
#[test]
fn every_delivery_refusal_preserves_code_and_arguments() {
    use Argument::{Float as F, Text as T, Unsigned as U};
    let cases = [
        data(
            || particle_rate("sparks", 120, 60),
            "E0851",
            vec![T("sparks"), U(120), U(60)],
        ),
        data(
            || atlas_size(2, 3, 24, 4),
            "E0200",
            vec![U(2), U(3), U(24), U(4)],
        ),
        data(
            || atlas_grid(2, 3, 4, 5),
            "E0201",
            vec![U(2), U(3), U(4), U(5)],
        ),
        data(|| cell(8, 7), "E0202", vec![U(8), U(7)]),
        data(
            || region(1, 2, 3, 4, 5, 6),
            "E0203",
            vec![U(1), U(2), U(3), U(4), U(5), U(6)],
        ),
        data(|| alpha("Sprite tint"), "E0204", vec![T("Sprite tint")]),
        data(|| circle(-1.), "E0205", vec![F((-1f32).to_bits())]),
        data(
            || ring(1., -2.),
            "E0206",
            vec![F(1f32.to_bits()), F((-2f32).to_bits())],
        ),
        data(
            || arc(1., 2., 3., f32::INFINITY),
            "E0207",
            vec![
                F(1f32.to_bits()),
                F(2f32.to_bits()),
                F(3f32.to_bits()),
                F(f32::INFINITY.to_bits()),
            ],
        ),
        data(
            || box_corner(1., 2., 3.),
            "E0208",
            vec![F(1f32.to_bits()), F(2f32.to_bits()), F(3f32.to_bits())],
        ),
        data(
            || line(1., 2., -3.),
            "E0209",
            vec![F(1f32.to_bits()), F(2f32.to_bits()), F((-3f32).to_bits())],
        ),
        data(
            || capsule(1., 2., -3.),
            "E0210",
            vec![F(1f32.to_bits()), F(2f32.to_bits()), F((-3f32).to_bits())],
        ),
        data(|| outline(-1.), "E0211", vec![F((-1f32).to_bits())]),
        data(|| number(0.), "E0212", vec![F(0)]),
        data(
            || order_y(f32::NEG_INFINITY),
            "E0213",
            vec![F(f32::NEG_INFINITY.to_bits())],
        ),
    ];
    for case in cases {
        if cfg!(exact_2d_seed_refusal) {
            assert!(case.unwrap_err().contains("refusal arguments"));
        } else {
            case.unwrap();
        }
    }
}
