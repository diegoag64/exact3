//! Construction refusals keep their development sentences, including float precision.

use exact_game_clips::{Clip, ClipError, Key, Kind, Library, Space, Spring};
use exact_game_core::math::Quat;

fn message<T>(result: Result<T, ClipError>) -> String {
    result.err().expect("a refused construction").to_string()
}

#[test]
fn construction_refusals_keep_their_sentences() {
    assert_eq!(
        format!("{:?}", Clip::build("a", 0).finish().unwrap_err()),
        "ClipError(\"clip `a`: a length of 0 ticks; make it 1 to 65535\")"
    );
    let clip = |draft: exact_game_clips::Draft| message(draft.finish());
    let cases = [
        (clip(Clip::build("a", 0)), "clip `a`: a length of 0 ticks; make it 1 to 65535"),
        (clip(Clip::build("a", 1).channel("x", Kind::Number, vec![Key::step(0, 1.0f32)]).channel("x", Kind::Number, vec![])), "clip `a`: two channels are named `x`; rename one"),
        (clip(Clip::build("a", 1).channel("x", Kind::Number, vec![])), "clip `a`: channel `x` has no keys; give it one"),
        (clip(Clip::build("a", 1).channel("x", Kind::Number, vec![Key::step(2, 1.0f32)])), "clip `a`: channel `x`, key 0 is at tick 2; keys are in increasing ticks within the clip"),
        (clip(Clip::build("a", 1).channel("x", Kind::Number, vec![Key::step(0, f32::NAN)])), "clip `a`: channel `x`, key 0 holds a value that is not a finite Number; build it with `Key::{step, linear, cubic}` from a finite value"),
        (clip(Clip::build("a", 1).channel("r", Kind::Rotation, vec![Key::step(0, Quat { x: 0.0, y: 0.0, z: 0.0, w: 2.0 })])), "clip `a`: channel `r`, key 0 is not a unit quaternion; normalize it"),
        (clip(Clip::build("a", 1).channel("f", Kind::Frame, vec![Key::linear(0, 1)])), "clip `a`: channel `f`, key 0: a frame is a whole number from -2^24 to 2^24 that steps; use `Key::step` with a frame in that range"),
        (clip(Clip::build("a", 1).marker(2, "end")), "clip `a`: marker `end` is at tick 2, past the clip's end"),
        (clip(Clip::build("a", 1).root("absent")), "clip `a`: its root names no `Vec3` channel; name one that is"),
    ];
    for (got, expected) in cases {
        assert_eq!(got, expected);
    }
    let a = Clip::build("a", 1).finish().unwrap();
    let id = a.id();
    assert_eq!(
        message(Library::new(vec![a.clone(), a.clone()], vec![])),
        "two clips are named `a`; rename one"
    );
    let space = |s| message(Library::new(vec![a.clone()], vec![s]));
    assert_eq!(
        space(Space::line("s", &[])),
        "blend space `s`: give it at least one point, at finite coordinates"
    );
    assert_eq!(
        space(Space::line("s", &[(0.0, exact_game_clips::ClipId(0))])),
        "blend space `s`: ClipId(0) is in no clip of the library"
    );
    assert_eq!(
        space(Space::line("s", &[(1.0, id), (0.0, id)])),
        "blend space `s`: over one parameter, points are at increasing values"
    );
    assert_eq!(
        space(Space::plane("s", &[([0.0, 0.0], id)], &[[0, 1, 2]])),
        "blend space `s`: triangle [0, 1, 2] names a point it does not have"
    );
    let points = [([0.0, 0.0], id), ([1.0, 0.0], id), ([2.0, 0.0], id)];
    assert_eq!(space(Space::plane("s", &points, &[[0, 1, 2]])), "blend space `s`: triangle [0, 1, 2] is too thin to weigh by (twice its area is at most 0.000001 of its longest edge squared); move a point");
    let s = Space::line("s", &[(0.0, id)]);
    assert_eq!(
        message(Library::new(vec![a.clone()], vec![s.clone(), s.clone()])),
        "two blend spaces are named `s`; rename one"
    );
    let library = Library::new(vec![a], vec![s]).unwrap();
    assert_eq!(
        message(library.weights(exact_game_clips::SpaceId::of("s"), [f32::NAN, -0.0])),
        "blend space `s` at [NaN, -0.0]: give it a finite parameter"
    );
}

#[test]
fn spring_refusals_keep_their_sentences() {
    let cases = [
        (Spring::new(f32::NAN, 1.0, 0.0, 1.0), 60, "give it finite numbers"),
        (Spring::new(0.0, 1.0, 0.0, 1.0), 0, "give it a tick rate above zero"),
        (Spring::new(0.0, 0.0, 0.0, 1.0), 60, "raise its stiffness above zero"),
        (Spring::new(0.0, 1.0, 0.0, 0.0), 60, "raise its mass above zero"),
        (Spring::new(0.0, 1.0, -1.0, 1.0), 60, "raise its damping to zero or more"),
        (Spring { velocity: 1e30, ..Spring::new(0.0, 1e-30, 0.0, 1.0) }, 60, "it can swing past what an `f32` holds; lower its velocity or its mass, or raise its stiffness"),
        (Spring { target: 0.0, ..Spring::new(1e30, 1e30, 0.0, 1e-30) }, 60, "it can move faster than an `f32` holds; lower its stiffness or its distance from the target, or raise its mass"),
    ];
    for (spring, hz, why) in cases {
        let expected = format!(
            "a spring of stiffness {}, damping {} and mass {} at {hz} ticks a second: {why}",
            spring.stiffness, spring.damping, spring.mass
        );
        assert_eq!(message(spring.check(hz)), expected);
    }
}

#[test]
fn cubic_limits_collisions_and_overflow_keep_their_sentences() {
    assert_eq!(
        message(Clip::flipbook("a", &[0, 1], u32::MAX)),
        "flipbook `a` is too long"
    );
    let keys = vec![Key::cubic(0, 3e38f32, 1e38, 0.0), Key::linear(4, 3e38f32)];
    let bound = f64::from(3e38f32) + 4.0 / 27.0 * 4.0 * f64::from(1e38f32);
    assert_eq!(message(Clip::build("a", 4).channel("n", Kind::Number, keys).finish()), format!("clip `a`: channel `n`, key 0, a cubic leaving with [1e38, 0.0, 0.0, 0.0] and arriving with [0.0, 0.0, 0.0, 0.0]: it can reach {bound:e}, past what an `f32` holds; shorten the tangents"));
    let q = Quat::IDENTITY;
    let out = Quat { w: -4.0, ..q };
    let into = Quat { w: 4.0, ..q };
    let keys = vec![Key::cubic(0, q, out, into), Key::linear(1, q)];
    assert_eq!(message(Clip::build("a", 1).channel("r", Kind::Rotation, keys).finish()), "clip `a`: channel `r`, key 0, a cubic leaving with [0.0, 0.0, 0.0, -4.0] and arriving with [0.0, 0.0, 0.0, 4.0]: a rotation cubic can come within 0.000 of zero at 0.500 of the way, \\below 0.25, where it turns too fast to read; shorten the tangents");
    let spring = Spring::new(0.0, 1e20, 0.0, 1e-20);
    let turns =
        (f64::from(spring.stiffness) / f64::from(spring.mass)).sqrt() / core::f64::consts::TAU;
    assert_eq!(message(spring.check(1)), format!("a spring of stiffness {}, damping 0 and mass {} at 1 ticks a second: it turns {turns:e} times a tick, 2^28 or more, and would lose its phase; lower its stiffness, or raise its mass, its damping or the tick rate", spring.stiffness, spring.mass));
    let [a, b] = ["clip-be7b4a22a7740d14", "clip-a530dd7e19b682cf"];
    let clip = |name| Clip::build(name, 1).finish().unwrap();
    let id = exact_game_clips::ClipId::of(a).0;
    assert_eq!(
        message(Library::new(vec![clip(a), clip(b)], vec![])),
        format!("clips `{b}` and `{a}` have one id, ClipId({id}); rename one")
    );
    let space = |name| Space::line(name, &[(0.0, exact_game_clips::ClipId(id))]);
    assert_eq!(
        message(Library::new(vec![clip(a)], vec![space(a), space(b)])),
        format!("blend spaces `{b}` and `{a}` have one id, SpaceId({id}); rename one")
    );
}

fn receipt(seed: bool) -> Result<(), &'static str> {
    use exact_game_core::data::refusal::{Argument, Refusal};
    let mut error = Clip::build("a", 0).finish().unwrap_err().0.data;
    if seed {
        error.arguments.clear();
    }
    let expected = Refusal {
        code: "E0800",
        arguments: vec![
            Argument::Owned("a".into()),
            Argument::Nested(Box::new(Refusal {
                code: "E0802",
                arguments: vec![Argument::Unsigned(0), Argument::Unsigned(65535)],
            })),
        ],
    };
    (error == expected)
        .then_some(())
        .ok_or("the refusal lost its arguments")
}

#[test]
fn construction_refusals_carry_codes_and_plain_arguments() {
    receipt(false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_refusal_without_its_arguments_is_refused() {
    assert_eq!(receipt(true), Err("the refusal lost its arguments"));
}
