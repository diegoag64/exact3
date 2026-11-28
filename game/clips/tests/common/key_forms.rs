use crate::clip::{blend, value_at, value_from};
use crate::{Channel, Interp, Key, Kind, Value, UNSEEDED};
use exact_game_asset::animation::CurveKey;
use exact_game_math::Quat;

#[test]
fn every_kind_reads_the_same_keys_through_both_forms() {
    for kind in [
        Kind::Number,
        Kind::Vec2,
        Kind::Vec3,
        Kind::Rotation,
        Kind::Colour,
        Kind::Frame,
    ] {
        let width = match kind {
            Kind::Number | Kind::Frame => 1,
            Kind::Vec2 => 2,
            Kind::Vec3 => 3,
            Kind::Rotation | Kind::Colour => 4,
        };
        for interpolation in 0..if kind == Kind::Frame { 1 } else { 3 } {
            let channels: Vec<_> = (0..3)
                .map(|c| {
                    let keys = [0, 2, 6, 9]
                        .into_iter()
                        .enumerate()
                        .map(|(i, tick)| {
                            let value = if kind == Kind::Rotation {
                                Quat::from_axis_angle(
                                    exact_game_math::Vec3::Z,
                                    (i + c) as f32 * 0.3,
                                )
                                .pack()
                            } else {
                                std::array::from_fn(|j| {
                                    if j < width {
                                        (i + c + j) as f32
                                    } else {
                                        0.0
                                    }
                                })
                            };
                            let tangent =
                                std::array::from_fn(|j| if j < width { 0.1 } else { 0.0 });
                            Key {
                                tick,
                                value,
                                interp: match interpolation {
                                    0 => Interp::Step,
                                    1 => Interp::Linear,
                                    _ => Interp::Cubic {
                                        out: tangent,
                                        into: tangent,
                                    },
                                },
                            }
                        })
                        .collect();
                    Channel {
                        name: "curve".into(),
                        kind,
                        keys,
                    }
                })
                .collect();
            for count in 1..=3 {
                for pos in [0, 1, 32768, 65536, 131072, 393216, 589824, 786432] {
                    let mut named = [([0.0; 4], 0.0, false); 3];
                    let mut indexed = named;
                    for i in 0..count {
                        let (a, step) = value_at(&channels[i], pos, UNSEEDED);
                        named[i] = (a, (i + 1) as f32, step);
                        let (b, step) = value_from(
                            kind,
                            4,
                            |k| {
                                let key = channels[i].keys[k];
                                let (out, into) = match key.interp {
                                    Interp::Cubic { out, into } => (out, into),
                                    _ => ([0.0; 4], [0.0; 4]),
                                };
                                unpack(CurveKey {
                                    tick: key.tick,
                                    interpolation,
                                    value: key.value,
                                    out,
                                    into,
                                })
                            },
                            pos,
                            UNSEEDED,
                        );
                        indexed[i] = (b, (i + 1) as f32, step);
                    }
                    assert_eq!(
                        blend(kind, &named[..count], UNSEEDED).map(f32::to_bits),
                        blend(kind, &indexed[..count], UNSEEDED).map(f32::to_bits)
                    );
                }
            }
        }
    }
}

fn unpack(key: CurveKey) -> Key {
    Key {
        tick: key.tick,
        value: key.value,
        interp: match key.interpolation {
            0 => Interp::Step,
            1 => Interp::Linear,
            _ => Interp::Cubic {
                out: key.out,
                into: key.into,
            },
        },
    }
}

#[test]
#[cfg(debug_assertions)]
fn raw_curve_entry_refuses_empty_runs_and_invalid_weights() {
    assert!(super::sample(Kind::Number, 0, |_| panic!("empty run read"), 0).is_none());
    assert!(super::blend(Kind::Number, &[]).is_none());
    for weight in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert!(super::blend(Kind::Number, &[([1.0; 4], weight, false)]).is_none());
    }
    assert!(super::blend(Kind::Number, &[([1.0; 4], 1.0, false)]).is_some());
}

#[test]
#[cfg(debug_assertions)]
fn public_blends_refuse_a_fourth_entry_before_rotation_indexing() {
    let entries = [([0.0, 0.0, 0.0, 1.0], 1.0, false); 4];
    for kind in [Kind::Rotation, Kind::Number] {
        assert!(super::blend(kind, &entries[..3]).is_some());
        assert!(super::blend(kind, &entries).is_none());
    }
}
