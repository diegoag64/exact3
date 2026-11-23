//! Curves as data, and tracks whose fixed-point starts fall between ticks.

use exact_game_core::data;
use exact_game_core::math::{acos, atan2, sin, sqrt, Lerp, Quat, Vec2, Vec3};
#[cfg(debug_assertions)]
use exact_game_core::TrackFault;
use exact_game_core::{Curve, Phase, Tick, Track, TrackValue};

#[test]
fn every_curve_has_a_stable_data_tag() {
    let curves = [
        Curve::Linear,
        Curve::EaseIn,
        Curve::EaseOut,
        Curve::EaseInOut,
        Curve::Step,
    ];
    for (tag, curve) in curves.into_iter().enumerate() {
        assert_eq!(data::encode(&curve), (tag as u32).to_le_bytes());
        assert_eq!(data::decode::<Curve>(&data::encode(&curve)).unwrap(), curve);
    }
}

fn curve_table(ease: impl Fn(Curve, f32) -> f32) -> u64 {
    let mut hash = data::Hasher::new();
    for curve in [
        Curve::Linear,
        Curve::EaseIn,
        Curve::EaseOut,
        Curve::EaseInOut,
        Curve::Step,
    ] {
        for i in 0..64 {
            hash.u64(u64::from(ease(curve, (i as f32 - 8.0) / 47.0).to_bits()));
        }
    }
    hash.finish()
}

#[test]
fn ease_has_the_pinned_native_table() {
    assert_eq!(curve_table(Curve::ease), 0xf48c_5553_d00d_9b7d);
}

#[test]
#[should_panic(expected = "left")]
fn seeded_linear_easing_for_every_curve_is_refused() {
    assert_eq!(
        curve_table(|curve, t| curve.ease(t) + 1.0),
        0xf48c_5553_d00d_9b7d,
        "the seeded curve table left the pin"
    );
}

#[test]
fn integer_phase_boundaries_are_exact_at_short_and_large_durations() {
    let durations = [1, 127, 128, 512, 65_536, 1 << 31];
    let curves = [
        Curve::Linear,
        Curve::EaseIn,
        Curve::EaseOut,
        Curve::EaseInOut,
        Curve::Step,
    ];
    for ticks in durations {
        for bits in 0..=u16::MAX {
            for curve in curves {
                let track = Track {
                    value: 0.0f32,
                    target: 1.0,
                    start: Tick(3),
                    phase: Phase::from_bits(bits),
                    ticks,
                    curve,
                };
                let end = u64::from(bits) + u64::from(ticks) * 65_536;
                let end_tick = Tick(3 + end / 65_536);
                let end_phase = Phase::from_bits((end % 65_536) as u16);
                assert_eq!(
                    track.at(end_tick, end_phase.as_f32()).to_bits(),
                    1.0f32.to_bits()
                );
                let before = end - 1;
                let before_tick = Tick(3 + before / 65_536);
                let before_phase = Phase::from_bits((before % 65_536) as u16);
                if curve == Curve::Step {
                    assert_eq!(
                        track.at(before_tick, before_phase.as_f32()).to_bits(),
                        0.0f32.to_bits(),
                        "duration {ticks}, start phase {bits}"
                    );
                }
                if bits != 0 {
                    let prior = Phase::from_bits(bits - 1);
                    assert_eq!(
                        track.at(Tick(3), prior.as_f32()).to_bits(),
                        0.0f32.to_bits()
                    );
                }
                assert_eq!(
                    track.at(Tick(3), Phase::from_bits(bits).as_f32()).to_bits(),
                    0.0f32.to_bits()
                );
            }
        }
    }
}

#[test]
fn interpolation_keeps_a_fraction_finer_than_phase_units() {
    let track = Track {
        value: 0.0f32,
        target: 1.0,
        start: Tick(0),
        phase: Phase::ZERO,
        ticks: 1,
        curve: Curve::Linear,
    };
    let fraction = 1.0f32 / 800.0;
    assert_eq!(
        track.at_fraction(Tick(0), fraction).to_bits(),
        fraction.to_bits()
    );
}

fn old_linear(value: f32, target: f32, elapsed: u32, duration: u32) -> f32 {
    let elapsed = elapsed as f32;
    let duration = duration as f32;
    if elapsed <= 0.0 {
        value
    } else if elapsed >= duration {
        target
    } else {
        value.lerp(target, elapsed / duration)
    }
}

#[test]
fn large_linear_tracks_keep_the_old_endpoint_and_values() {
    let values = [(1.0e8f32, 1.0f32), (-1.0e8, 3.0), (16_777_216.0, -7.0)];
    for duration in [1 << 20, 1 << 24, 1 << 25, 1 << 31] {
        for elapsed in [1, duration / 3, duration / 2, duration - 1] {
            for (value, target) in values {
                let track = Track {
                    value,
                    target,
                    start: Tick(0),
                    phase: Phase::ZERO,
                    ticks: duration,
                    curve: Curve::Linear,
                };
                assert_eq!(
                    track.at(Tick(u64::from(elapsed)), 0.0).to_bits(),
                    old_linear(value, target, elapsed, duration).to_bits(),
                    "duration {duration}, elapsed {elapsed}, {value} to {target}"
                );
            }
        }
    }
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "float boundary completed a step early")]
fn seeded_float_boundary_is_refused() {
    let track = Track {
        value: 0.0f32,
        target: 1.0,
        start: Tick(0),
        phase: Phase::from_bits(1),
        ticks: 512,
        curve: Curve::Step,
    };
    let seeded = track.at_seeded(Tick(512), 0.0, TrackFault::FloatBoundary);
    assert_eq!(
        seeded.to_bits(),
        track.value.to_bits(),
        "float boundary completed a step early"
    );
}

#[test]
fn zero_duration_completes_at_its_start_for_every_curve() {
    for curve in [
        Curve::Linear,
        Curve::EaseIn,
        Curve::EaseOut,
        Curve::EaseInOut,
        Curve::Step,
    ] {
        let track = Track {
            value: 0.0f32,
            target: 1.0,
            start: Tick(7),
            phase: Phase::ZERO,
            ticks: 0,
            curve,
        };
        assert_eq!(
            track.at(Tick(7), 0.0).to_bits(),
            1.0f32.to_bits(),
            "{curve:?}"
        );
    }
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "zero-duration seed kept the old value")]
fn seeded_zero_duration_value_is_refused() {
    let track = Track {
        value: 0.0f32,
        target: 1.0,
        start: Tick(7),
        phase: Phase::ZERO,
        ticks: 0,
        curve: Curve::Linear,
    };
    let seeded = track.at_seeded(Tick(7), 0.0, TrackFault::ZeroDurationValue);
    assert_eq!(
        seeded.to_bits(),
        1.0f32.to_bits(),
        "zero-duration seed kept the old value"
    );
}

#[test]
fn retarget_refuses_a_non_finite_target_for_every_field_type() {
    fn refused(run: impl FnOnce()) {
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
            .expect_err("a non-finite target was accepted");
        let sentence = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap();
        assert!(sentence.contains("finite target"), "{sentence}");
        assert!(
            sentence.contains("pass a value with finite fields"),
            "{sentence}"
        );
    }
    refused(|| {
        Track::constant(0.0f32).retarget(Tick(0), Phase::ZERO, f32::NAN, 1);
    });
    refused(|| {
        Track::constant(Vec2::ZERO).retarget(Tick(0), Phase::ZERO, Vec2::new(f32::NAN, 0.0), 1);
    });
    refused(|| {
        Track::constant(Vec3::ZERO).retarget(
            Tick(0),
            Phase::ZERO,
            Vec3::new(0.0, f32::INFINITY, 0.0),
            1,
        );
    });
    refused(|| {
        Track::constant([0.0f32; 4]).retarget(
            Tick(0),
            Phase::ZERO,
            [0.0, 0.0, f32::NEG_INFINITY, 0.0],
            1,
        );
    });
    refused(|| {
        Track::constant(Quat::IDENTITY).retarget(
            Tick(0),
            Phase::ZERO,
            Quat {
                x: f32::NAN,
                ..Quat::IDENTITY
            },
            1,
        );
    });
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "non-finite target seed was accepted")]
fn seeded_retarget_without_finite_validation_is_refused() {
    let seeded = Track::constant(0.0f32).retarget_seeded(
        Tick(0),
        Phase::ZERO,
        f32::NAN,
        1,
        TrackFault::NonFiniteTarget,
    );
    assert!(
        seeded.target.is_finite(),
        "non-finite target seed was accepted"
    );
}

trait Bits: Copy + Lerp + TrackValue + std::fmt::Debug {
    fn random(next: &mut impl FnMut() -> u32) -> Self;
    fn bits(self) -> Vec<u32>;
    fn distance(self, other: Self) -> f32;
    fn span(self, other: Self) -> f32 {
        self.distance(other)
    }
    fn speed(self, other: Self, eased: f32, derivative: f32, ticks: u32) -> f32 {
        let _ = eased;
        self.span(other) * derivative / ticks as f32
    }
    fn max_speed(self, other: Self, curve: Curve, ticks: u32) -> f32 {
        self.span(other) * max_derivative(curve) / ticks as f32
    }
}

impl Bits for f32 {
    fn random(next: &mut impl FnMut() -> u32) -> Self {
        (next() % 2001) as f32 / 100.0 - 10.0
    }
    fn bits(self) -> Vec<u32> {
        vec![self.to_bits()]
    }
    fn distance(self, other: Self) -> f32 {
        (self - other).abs()
    }
}

impl Bits for Vec2 {
    fn random(next: &mut impl FnMut() -> u32) -> Self {
        Vec2::new(f32::random(next), f32::random(next))
    }
    fn bits(self) -> Vec<u32> {
        vec![self.x.to_bits(), self.y.to_bits()]
    }
    fn distance(self, other: Self) -> f32 {
        (self.x - other.x).abs().max((self.y - other.y).abs())
    }
}

impl Bits for Vec3 {
    fn random(next: &mut impl FnMut() -> u32) -> Self {
        Vec3::new(f32::random(next), f32::random(next), f32::random(next))
    }
    fn bits(self) -> Vec<u32> {
        vec![self.x.to_bits(), self.y.to_bits(), self.z.to_bits()]
    }
    fn distance(self, other: Self) -> f32 {
        (self.x - other.x)
            .abs()
            .max((self.y - other.y).abs())
            .max((self.z - other.z).abs())
    }
}

impl Bits for [f32; 4] {
    fn random(next: &mut impl FnMut() -> u32) -> Self {
        std::array::from_fn(|_| f32::random(next))
    }
    fn bits(self) -> Vec<u32> {
        self.into_iter().map(f32::to_bits).collect()
    }
    fn distance(self, other: Self) -> f32 {
        self.into_iter()
            .zip(other)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max)
    }
}

impl Bits for Quat {
    fn random(next: &mut impl FnMut() -> u32) -> Self {
        let axis =
            Vec3::new(f32::random(next), f32::random(next), f32::random(next)).normalize_or_zero();
        Quat::from_axis_angle(axis, f32::random(next))
    }
    fn bits(self) -> Vec<u32> {
        vec![
            self.x.to_bits(),
            self.y.to_bits(),
            self.z.to_bits(),
            self.w.to_bits(),
        ]
    }
    fn distance(self, other: Self) -> f32 {
        let sign = if self.dot(other) < 0.0 { -1.0 } else { 1.0 };
        let difference = [
            self.x - sign * other.x,
            self.y - sign * other.y,
            self.z - sign * other.z,
            self.w - sign * other.w,
        ];
        let sum = [
            self.x + sign * other.x,
            self.y + sign * other.y,
            self.z + sign * other.z,
            self.w + sign * other.w,
        ];
        let norm = |v: [f32; 4]| sqrt(v.into_iter().map(|x| x * x).sum());
        4.0 * atan2(norm(difference), norm(sum))
    }
    fn speed(self, other: Self, eased: f32, derivative: f32, ticks: u32) -> f32 {
        rotation_rate(self, other, eased) * derivative / ticks as f32
    }
    fn max_speed(self, other: Self, curve: Curve, ticks: u32) -> f32 {
        let cosine = self.dot(other).abs().min(1.0);
        let sine = sin(acos(cosine));
        4.0 * sine / (1.0 + cosine) * max_derivative(curve) / ticks as f32
    }
}

fn rotation_rate(a: Quat, b: Quat, eased: f32) -> f32 {
    let cosine = a.dot(b).abs().min(1.0);
    let sine = sin(acos(cosine));
    let opposite = 1.0 - eased;
    let length2 = opposite * opposite + eased * eased + 2.0 * opposite * eased * cosine;
    2.0 * sine / length2
}

fn derivative(curve: Curve, t: f32) -> f32 {
    match curve {
        Curve::Linear => 1.0,
        Curve::EaseIn => 2.0 * t,
        Curve::EaseOut => 2.0 * (1.0 - t),
        Curve::EaseInOut => 6.0 * t * (1.0 - t),
        Curve::Step => f32::INFINITY,
    }
}

fn max_derivative(curve: Curve) -> f32 {
    match curve {
        Curve::Linear => 1.0,
        Curve::EaseIn | Curve::EaseOut => 2.0,
        Curve::EaseInOut => 1.5,
        Curve::Step => f32::INFINITY,
    }
}

fn adjacent(tick: Tick, phase: Phase) -> ((Tick, Phase), (Tick, Phase)) {
    let before = match phase.bits() {
        0 => (Tick(tick.0 - 1), Phase::from_bits(u16::MAX)),
        bits => (tick, Phase::from_bits(bits - 1)),
    };
    let after = match phase.bits() {
        u16::MAX => (Tick(tick.0 + 1), Phase::ZERO),
        bits => (tick, Phase::from_bits(bits + 1)),
    };
    (before, after)
}

fn old_speed<T: Bits>(track: &Track<T>, now: Tick, phase: Phase) -> f32 {
    if now < track.start {
        return 0.0;
    }
    let elapsed = (now.0 - track.start.0) * 65_536 + u64::from(phase.bits());
    let start = u64::from(track.phase.bits());
    if elapsed <= start {
        return 0.0;
    }
    let elapsed = elapsed - start;
    let duration = u64::from(track.ticks) * 65_536;
    if elapsed > duration || duration == 0 {
        return 0.0;
    }
    let t = elapsed as f32 / duration as f32;
    track.value.speed(
        track.target,
        track.curve.ease(t),
        derivative(track.curve, t),
        track.ticks,
    )
}

fn check_retarget<T: Bits>(
    old: Track<T>,
    now: Tick,
    phase: Phase,
    to: T,
    new_ticks: u32,
    label: &str,
) {
    let moved = old.retarget(now, phase, to, new_ticks);
    let here = old.at(now, phase.as_f32());
    assert_eq!(moved.at(now, phase.as_f32()).bits(), here.bits(), "{label}");
    if old.curve == Curve::Step {
        return;
    }
    let (before, after) = adjacent(now, phase);
    let before = old.at(before.0, before.1.as_f32());
    let after = moved.at(after.0, after.1.as_f32());
    let measured = (before.distance(here) + here.distance(after)) * 65_536.0;
    let bound = old_speed(&old, now, phase) + here.max_speed(to, old.curve, new_ticks) + 0.75;
    assert!(
        measured <= bound,
        "{label}: derivative jump {measured} exceeds {bound}"
    );
}

fn exact_retargets<T: Bits>(curve: Curve) {
    let mut state = 0x6a09_e667u32;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state
    };
    for case in 0..1000 {
        let value = T::random(&mut next);
        let target = T::random(&mut next);
        let to = T::random(&mut next);
        let start = Tick(u64::from(next() % 100));
        let ticks = next() % 63 + 1;
        let now = Tick(start.0 + u64::from(next() % ticks));
        let phase = Phase::from_bits(((next() >> 16) as u16).clamp(1, u16::MAX - 1));
        let old = Track {
            value,
            target,
            start,
            phase: Phase::ZERO,
            ticks,
            curve,
        };
        let new_ticks = next() % 63 + 1;
        check_retarget(
            old,
            now,
            phase,
            to,
            new_ticks,
            &format!("case {case}, {curve:?}"),
        );
    }
    let value = T::random(&mut next);
    let target = T::random(&mut next);
    let to = T::random(&mut next);
    let old = Track {
        value,
        target,
        start: Tick(20),
        phase: Phase::ZERO,
        ticks: 4,
        curve,
    };
    for (label, now, phase) in [
        ("before start", Tick(19), Phase::from_bits(u16::MAX)),
        ("at start", Tick(20), Phase::ZERO),
        ("beside start", Tick(20), Phase::from_bits(1)),
        ("before end", Tick(23), Phase::from_bits(u16::MAX)),
        ("at end", Tick(24), Phase::ZERO),
        ("beside end", Tick(24), Phase::from_bits(1)),
    ] {
        check_retarget(old, now, phase, to, 3, label);
    }
}

#[test]
fn a_retarget_is_exact_at_1000_cases_a_curve_and_field_type() {
    for curve in [
        Curve::Linear,
        Curve::EaseIn,
        Curve::EaseOut,
        Curve::EaseInOut,
        Curve::Step,
    ] {
        exact_retargets::<f32>(curve);
        exact_retargets::<Vec2>(curve);
        exact_retargets::<Vec3>(curve);
        exact_retargets::<[f32; 4]>(curve);
        exact_retargets::<Quat>(curve);
    }
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "retarget jumped")]
fn seeded_retarget_from_the_old_end_is_refused() {
    let track = Track {
        value: Quat::IDENTITY,
        target: Quat::from_axis_angle(Vec3::Z, 1.0),
        start: Tick(3),
        phase: Phase::ZERO,
        ticks: 8,
        curve: Curve::EaseInOut,
    };
    let phase = Phase::from_bits(0x5a5a);
    let mut moved = track.retarget(Tick(6), phase, Quat::from_axis_angle(Vec3::Y, 2.0), 5);
    moved.value = track.target;
    assert_eq!(
        moved.at(Tick(6), phase.as_f32()).bits(),
        track.at(Tick(6), phase.as_f32()).bits(),
        "the seeded retarget jumped from the old track's sample"
    );
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "component-distance seed admitted")]
fn seeded_component_difference_rotation_bound_is_refused() {
    let old = Track {
        value: Quat::IDENTITY,
        target: Quat::from_axis_angle(Vec3::Z, core::f32::consts::PI),
        start: Tick(0),
        phase: Phase::ZERO,
        ticks: 1,
        curve: Curve::EaseInOut,
    };
    let phase = Phase::from_bits(1 << 15);
    let here = old.at(Tick(0), phase.as_f32());
    let moved = old.retarget(Tick(0), phase, here, 1);
    let before = old.at(Tick(0), Phase::from_bits(phase.bits() - 1).as_f32());
    let after = moved.at(Tick(0), Phase::from_bits(phase.bits() + 1).as_f32());
    let angular = (before.distance(here) + here.distance(after)) * 65_536.0;
    let component = |a: Quat, b: Quat| {
        (a.x - b.x)
            .abs()
            .max((a.y - b.y).abs())
            .max((a.z - b.z).abs())
            .max((a.w - b.w).abs())
    };
    let seeded = (component(before, here) + component(here, after)) * 65_536.0;
    assert!(angular <= seeded + 0.1, "component-distance seed admitted");
}

#[test]
fn an_on_tick_track_keeps_its_existing_encoding_fields() {
    let track = Track {
        value: 2.0f32,
        target: 6.0,
        start: Tick(10),
        phase: Phase::ZERO,
        ticks: 4,
        curve: Curve::EaseOut,
    };
    let mut bytes = data::Writer::new();
    bytes.f32(track.value);
    bytes.f32(track.target);
    exact_game_core::Data::encode(&track.start, &mut bytes);
    bytes.u32(track.ticks);
    bytes.u8(track.curve as u8);
    assert_eq!(bytes.as_bytes().len(), 21);
    assert_eq!(&bytes.as_bytes()[..8], &[0, 0, 0, 64, 0, 0, 192, 64]);
}
