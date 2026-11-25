//! A track's sampling is one definition (LLP 1183.008.004 G1 to G3): its shader
//! steps, run in Rust on words, give the 64-bit tick difference, and they and
//! `Track::at` give the values an independent reference gives (the arithmetic
//! sampling had before the definition), to the bit; its text is generated from it, so a constant changed in it
//! moves both halves; and a colour mixes under one integer rule. Each `seeded_`
//! test is a failure the check refuses.

use exact_game_core::math::{mix, Lerp};
use exact_game_core::{sampling, Curve, Phase, Tick, Track, TRACK_WGSL};

type Check = Result<(), String>;

const CURVES: [Curve; 5] = [
    Curve::Linear,
    Curve::EaseIn,
    Curve::EaseOut,
    Curve::EaseInOut,
    Curve::Step,
];

fn words(tick: Tick) -> (u32, u32) {
    (tick.0 as u32, (tick.0 >> 32) as u32)
}

/// The shader's steps for a difference of ticks: before the start, 2^32 ticks or
/// more past it, or the ticks between.
#[derive(Clone, Copy)]
struct Steps {
    started: fn(u32, u32, u32, u32) -> bool,
    past: fn(u32, u32, u32, u32) -> bool,
    ticks: fn(u32, u32) -> u32,
}

const DEFINED: Steps = Steps {
    started: sampling::exact_track_started,
    past: sampling::exact_track_past,
    ticks: sampling::exact_track_ticks,
};

/// The difference by words: `None` before the start, `Some(None)` from 2^32
/// ticks after it.
fn by_words(steps: Steps, tick: Tick, start: Tick) -> Option<Option<u32>> {
    let ((tl, th), (sl, sh)) = (words(tick), words(start));
    if !(steps.started)(tl, th, sl, sh) {
        return None;
    }
    if (steps.past)(tl, th, sl, sh) {
        return Some(None);
    }
    Some(Some((steps.ticks)(tl, sl)))
}

/// The ticks at which each case of the check samples a track of `ticks` from
/// `start`: a future start, the start, the last tick, one after the end, and
/// 2^32 ticks past the start.
fn cases(start: Tick, ticks: u32) -> Vec<Tick> {
    let end = start.0 + u64::from(ticks);
    vec![
        Tick(start.0.saturating_sub(1)),
        Tick(start.0.saturating_sub(1 << 32)),
        start,
        Tick(end.saturating_sub(1)),
        Tick(end),
        Tick(end + 1),
        Tick(start.0 + (1 << 32)),
        Tick(start.0 + (1 << 32) - 1),
        Tick(start.0 + (1 << 33) + 7),
    ]
}

/// The starts, durations and start phases each check samples.
const STARTS: [u64; 5] = [0, 30, (1 << 32) - 3, (1 << 32) + 5, u64::MAX - (1 << 34)];
const DURATIONS: [u32; 5] = [0, 1, 10, 600, u32::MAX];
const PHASES: [u16; 3] = [0, 0x8000, 1];

/// For every curve, at each case, a start at a phase and zero duration among
/// them: the word steps give the difference `Track::at` takes (the 64-bit one,
/// held at 2^32).
fn halves_agree(steps: Steps) -> Check {
    for start in STARTS.map(Tick) {
        for tick in DURATIONS.iter().flat_map(|&ticks| cases(start, ticks)) {
            let wide = tick.0.checked_sub(start.0);
            let expected = wide.map(|d| u32::try_from(d).ok());
            let found = by_words(steps, tick, start);
            if found != expected {
                return Err(format!(
                    "tick {tick:?} from {start:?}: the words give {found:?}, 64 bits {expected:?}"
                ));
            }
        }
    }
    Ok(())
}

/// One sample a value check takes: a number track from -2.5 to 7 and a colour
/// track between two words, at a tick and a phase, in either precision.
#[derive(Clone, Copy, Debug)]
struct Case {
    start: Tick,
    ticks: u32,
    phase: Phase,
    curve: Curve,
    tick: Tick,
    at: f32,
    full: bool,
}

const VALUE: f32 = -2.5;
const TARGET: f32 = 7.0;
const COLOUR: [u8; 4] = [0, 40, 200, 255];
const COLOUR_TARGET: [u8; 4] = [255, 41, 0, 255];

impl Case {
    fn track<T>(&self, value: T, target: T) -> Track<T> {
        Track {
            value,
            target,
            start: self.start,
            phase: self.phase,
            ticks: self.ticks,
            curve: self.curve,
        }
    }
}

/// Every case: each start, duration, start phase, curve, tick of [`cases`],
/// phase in `0..1` and precision.
fn every_case() -> Vec<Case> {
    let mut all = Vec::new();
    for start in STARTS.map(Tick) {
        for ticks in DURATIONS {
            for phase in PHASES.map(Phase::from_bits) {
                for curve in CURVES {
                    for tick in cases(start, ticks) {
                        for at in [0.0, 0.25, 0.5, 0.999] {
                            for full in [false, true] {
                                all.push(Case {
                                    start,
                                    ticks,
                                    phase,
                                    curve,
                                    tick,
                                    at,
                                    full,
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    all
}

/// Where a track is at a case, as `Track::sample` computed it before the
/// definition: the value before the start, the target from the end, or a
/// fraction to ease. Its arithmetic is its own: the 64-bit elapsed time in
/// 1/65536 ticks over the duration, or in full precision the caller's phase.
enum Reference {
    Value,
    Target,
    Eased(f32),
}

fn reference(case: &Case) -> Reference {
    let Some(whole) = case.tick.0.checked_sub(case.start.0) else {
        return Reference::Value;
    };
    if whole > u64::from(u32::MAX) {
        return Reference::Target;
    }
    let elapsed = whole * 65_536 + (case.at * 65_536.0) as u64;
    let begins = u64::from(case.phase.bits());
    if elapsed < begins {
        return Reference::Value;
    }
    let (elapsed, duration) = (elapsed - begins, u64::from(case.ticks) * 65_536);
    if duration == 0 || elapsed >= duration {
        return Reference::Target;
    }
    if elapsed == 0 || case.curve == Curve::Step {
        return Reference::Value;
    }
    let t = match case.full {
        true => (whole as f32 + case.at - case.phase.bits() as f32 / 65_536.0) / case.ticks as f32,
        false => elapsed as f32 / duration as f32,
    };
    if t >= 1.0 {
        return Reference::Target;
    }
    Reference::Eased(match case.curve {
        Curve::Linear => t,
        Curve::EaseIn => t * t,
        Curve::EaseOut => t * (2.0 - t),
        Curve::EaseInOut => t * t * (3.0 - 2.0 * t),
        Curve::Step => unreachable!("a step holds its value until its end"),
    })
}

/// The number and the colour word at a case, by the reference: a number mixes
/// as `a + (b - a) * t`, a channel under the stated integer rule.
fn expected(case: &Case) -> (f32, u32) {
    let (number, colour) = match reference(case) {
        Reference::Value => (VALUE, COLOUR),
        Reference::Target => (TARGET, COLOUR_TARGET),
        Reference::Eased(t) => {
            let w = ((t.clamp(0.0, 1.0) * 256.0 + 0.5) as u32).min(256);
            let channel = |i: usize| {
                let (a, b) = (u32::from(COLOUR[i]), u32::from(COLOUR_TARGET[i]));
                ((a * (256 - w) + b * w + 128) / 256) as u8
            };
            (VALUE + (TARGET - VALUE) * t, [0, 1, 2, 3].map(channel))
        }
    };
    (number, u32::from_le_bytes(colour))
}

/// Each case's number and colour word from `sampled` against the reference's,
/// to the bit.
fn values_agree(sampled: impl Fn(usize, &Case) -> (f32, u32)) -> Check {
    for (at, case) in every_case().iter().enumerate() {
        let (number, colour) = sampled(at, case);
        let (want, want_colour) = expected(case);
        if number.to_bits() != want.to_bits() || colour != want_colour {
            return Err(format!(
                "{case:?}: sampled {number} and {colour:#x}, the reference {want} and \
                 {want_colour:#x}"
            ));
        }
    }
    Ok(())
}

/// `Track::at` and `Track::at_fraction`, which run the definition.
fn by_track(_: usize, case: &Case) -> (f32, u32) {
    let (number, colour) = (case.track(VALUE, TARGET), case.track(COLOUR, COLOUR_TARGET));
    let (number, colour) = match case.full {
        true => (
            number.at_fraction(case.tick, case.at),
            colour.at_fraction(case.tick, case.at),
        ),
        false => (number.at(case.tick, case.at), colour.at(case.tick, case.at)),
    };
    (number, u32::from_le_bytes(colour))
}

/// The definition's shader steps on words: the fraction, then each value.
fn by_words_values(_: usize, case: &Case) -> (f32, u32) {
    let ((tl, th), (sl, sh)) = (words(case.tick), words(case.start));
    let (phase, curve) = (u32::from(case.phase.bits()), case.curve as u32);
    let fraction = sampling::exact_track_fraction(
        tl, th, case.at, sl, sh, phase, case.ticks, curve, case.full,
    );
    let (a, b) = (
        u32::from_le_bytes(COLOUR),
        u32::from_le_bytes(COLOUR_TARGET),
    );
    (
        sampling::exact_track_f32(VALUE, TARGET, fraction, curve),
        sampling::exact_track_colour(a, b, fraction, curve),
    )
}

#[test]
fn track_at_gives_the_values_sampling_gave_before_the_definition() {
    values_agree(by_track).unwrap();
}

#[test]
fn the_shaders_steps_on_words_give_the_values_sampling_gave_before() {
    values_agree(by_words_values).unwrap();
}

/// The definition, built apart from the tree with `from` replaced by `to`,
/// sampled at every case: what its shader steps give on words.
fn sampled_apart(from: &str, to: &str) -> Vec<(f32, u32)> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    let dir = apart_dir("reference");
    std::fs::create_dir_all(&dir).unwrap();
    let definition = std::fs::read_to_string(format!("{root}/core/src/sampling.rs")).unwrap();
    assert_eq!(
        definition.matches(from).count(),
        1,
        "the definition holds {from}"
    );
    std::fs::write(dir.join("sampling.rs"), definition.replace(from, to)).unwrap();
    let main = format!(
        r#"extern crate self as exact_game_math;
#[path = "{root}/math/src/shader_fns.rs"]
pub mod shader_fns;
#[path = "{root}/math/src/mix.rs"]
pub mod mix;
#[path = "sampling.rs"]
pub mod sampling;
fn main() {{
    let input = std::io::read_to_string(std::io::stdin()).unwrap();
    for line in input.lines() {{
        let n: Vec<u32> = line.split(' ').map(|w| w.parse().unwrap()).collect();
        let f = sampling::exact_track_fraction(
            n[0], n[1], f32::from_bits(n[2]), n[3], n[4], n[5], n[6], n[7], n[8] == 1,
        );
        let number = sampling::exact_track_f32(f32::from_bits(n[9]), f32::from_bits(n[10]), f, n[7]);
        println!("{{}} {{}}", number.to_bits(), sampling::exact_track_colour(n[11], n[12], f, n[7]));
    }}
}}
"#
    );
    std::fs::write(dir.join("main.rs"), main).unwrap();
    let built = std::process::Command::new("rustc")
        .args([
            "--edition",
            "2021",
            "--crate-name",
            "exact_game_math",
            "-Awarnings",
            "-O",
        ])
        .arg(dir.join("main.rs"))
        .arg("-o")
        .arg(dir.join("main"))
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let mut input = String::new();
    for case in every_case() {
        let ((tl, th), (sl, sh)) = (words(case.tick), words(case.start));
        let numbers = [
            tl,
            th,
            case.at.to_bits(),
            sl,
            sh,
            u32::from(case.phase.bits()),
            case.ticks,
            case.curve as u32,
            u32::from(case.full),
            VALUE.to_bits(),
            TARGET.to_bits(),
            u32::from_le_bytes(COLOUR),
            u32::from_le_bytes(COLOUR_TARGET),
        ];
        let line: Vec<String> = numbers.iter().map(u32::to_string).collect();
        input += &(line.join(" ") + "\n");
    }
    std::fs::write(dir.join("cases"), input).unwrap();
    let cases = std::fs::File::open(dir.join("cases")).unwrap();
    let ran = std::process::Command::new(dir.join("main"))
        .stdin(cases)
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let out = String::from_utf8(ran.stdout).unwrap();
    let pair = |line: &str| {
        let (n, c) = line.split_once(' ').unwrap();
        (f32::from_bits(n.parse().unwrap()), c.parse().unwrap())
    };
    out.lines().map(pair).collect()
}

/// The definition built apart as it is agrees with the reference: the seed
/// below changes only what it names.
#[test]
fn the_definition_built_apart_gives_the_values_sampling_gave_before() {
    let denominator = "/ (f32(ticks) * 65536.0f32);";
    let apart = sampled_apart(denominator, denominator);
    values_agree(|at, _| apart[at]).unwrap();
}

/// The fraction's denominator doubled in the definition moves both of its
/// halves alike; the reference refuses it.
#[test]
fn seeded_a_fraction_with_another_denominator_is_refused() {
    let doubled = sampled_apart(
        "/ (f32(ticks) * 65536.0f32);",
        "/ (f32(ticks) * 131072.0f32);",
    );
    let error = values_agree(|at, _| doubled[at]).expect_err("the denominator was not refused");
    assert!(error.contains("the reference"), "{error}");
}

#[test]
fn the_shaders_steps_on_words_give_the_64_bit_difference() {
    halves_agree(DEFINED).unwrap();
}

#[test]
fn seeded_a_32_bit_tick_difference_is_refused() {
    fn started(tl: u32, _: u32, sl: u32, _: u32) -> bool {
        tl >= sl
    }
    fn past(_: u32, _: u32, _: u32, _: u32) -> bool {
        false
    }
    let low_words = Steps {
        started,
        past,
        ticks: |tl, sl| tl.wrapping_sub(sl),
    };
    let error = halves_agree(low_words).expect_err("a 32-bit difference was not refused");
    assert!(error.contains("the words give"), "{error}");
}

/// Each curve's expression, as the definition writes it, is in the text, and
/// `Curve::ease` is the definition's.
#[test]
fn the_text_holds_each_curves_expression_from_the_definition() {
    let expressions = [
        (Curve::EaseIn, "if curve == 1u { return t * t; }"),
        (Curve::EaseOut, "if curve == 2u { return t * (2.0f - t); }"),
        (
            Curve::EaseInOut,
            "if curve == 3u { return t * t * (3.0f - 2.0f * t); }",
        ),
        (
            Curve::Step,
            "if curve == 4u { if t >= 1.0f { return 1.0f; } return 0.0f; }",
        ),
        (Curve::Linear, "return t; }"),
    ];
    // The text breaks lines where Rust prints tokens; compare words.
    let spaced = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (text, whole) = (spaced(sampling::TEXT), spaced(TRACK_WGSL));
    for (curve, expression) in expressions {
        assert!(text.contains(expression), "{curve:?}: {expression}");
        assert!(whole.contains(expression), "{curve:?} in TRACK_WGSL");
        for t in [-0.5f32, 0.0, 0.3, 0.5, 1.0, 1.5] {
            let defined = sampling::exact_track_ease(curve as u32, t);
            assert_eq!(
                curve.ease(t).to_bits(),
                defined.to_bits(),
                "{curve:?} at {t}"
            );
        }
    }
    assert!(TRACK_WGSL.starts_with(mix::TEXT) && TRACK_WGSL.ends_with(sampling::TEXT));
}

/// Builds the definition apart, from the sources in the tree, with EaseInOut's
/// `3.0` changed to `3.5` when `changed`, and reads its Rust (EaseInOut at 0.25)
/// and its text (whether it holds the changed constant). `text` is the text the
/// build reads: the definition's, or one written by hand.
fn build_apart(changed: bool, text: &str) -> (u32, bool) {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    let dir = std::env::temp_dir().join(format!(
        "exact-sampling-{}-{changed}-{}",
        std::process::id(),
        text.len()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let definition = std::fs::read_to_string(format!("{root}/core/src/sampling.rs")).unwrap();
    let from = "t * t * (3.0f32 - 2.0f32 * t)";
    assert!(
        definition.contains(from),
        "the definition has EaseInOut's expression"
    );
    let definition = match changed {
        true => definition.replace(from, "t * t * (3.5f32 - 2.0f32 * t)"),
        false => definition,
    };
    std::fs::write(dir.join("sampling.rs"), definition).unwrap();
    let main = format!(
        r#"extern crate self as exact_game_math;
#[path = "{root}/math/src/shader_fns.rs"]
pub mod shader_fns;
#[path = "{root}/math/src/mix.rs"]
pub mod mix;
#[path = "sampling.rs"]
pub mod sampling;
fn main() {{
    let text: &str = {text};
    let eased = sampling::exact_track_ease(3, 0.25).to_bits();
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    println!("{{eased}} {{}}", words.contains("3.5f - 2.0f * t"));
}}
"#
    );
    std::fs::write(dir.join("main.rs"), main).unwrap();
    let built = std::process::Command::new("rustc")
        .args([
            "--edition",
            "2021",
            "--crate-name",
            "exact_game_math",
            "-Awarnings",
        ])
        .arg(dir.join("main.rs"))
        .arg("-o")
        .arg(dir.join("main"))
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let ran = std::process::Command::new(dir.join("main"))
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let out = String::from_utf8(ran.stdout).unwrap();
    let (eased, holds) = out.trim().split_once(' ').unwrap();
    (eased.parse().unwrap(), holds == "true")
}

/// A constant changed in the definition moves its Rust and its text together.
fn both_halves_move(text: &str) -> Check {
    let (before, held) = build_apart(false, text);
    let (after, holds) = build_apart(true, text);
    if held || before == after {
        return Err(format!(
            "the Rust did not move: {before:#x}, {after:#x}, {held}"
        ));
    }
    if !holds {
        return Err("the Rust moved and the text did not".into());
    }
    Ok(())
}

#[test]
fn a_constant_changed_in_the_definition_moves_both_halves() {
    both_halves_move("sampling::TEXT").unwrap();
}

#[test]
fn seeded_text_written_by_hand_is_refused() {
    let by_hand = format!("{:?}", sampling::TEXT);
    let error = both_halves_move(&by_hand).expect_err("text written by hand was not refused");
    assert!(error.contains("the text did not"), "{error}");
}

/// A directory of its own for one build apart: tests run at once.
fn apart_dir(name: &str) -> std::path::PathBuf {
    static BUILDS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let build = BUILDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let pid = std::process::id();
    std::env::temp_dir().join(format!("exact-{name}-{pid}-{build}"))
}

/// Builds a definition apart with the generator from the tree, and gives the
/// compiler's refusal, if any.
fn refusal(definition: &str) -> Option<String> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    let dir = apart_dir("typed");
    std::fs::create_dir_all(&dir).unwrap();
    let main = format!(
        r#"extern crate self as exact_game_math;
#[path = "{root}/math/src/shader_fns.rs"]
pub mod shader_fns;
mod defined {{
    crate::shader_fns! {{ {definition} }}
}}
fn main() {{
    print!("{{}}", defined::TEXT);
}}
"#
    );
    std::fs::write(dir.join("main.rs"), main).unwrap();
    let built = std::process::Command::new("rustc")
        .args([
            "--edition",
            "2021",
            "--crate-name",
            "exact_game_math",
            "-Awarnings",
        ])
        .arg(dir.join("main.rs"))
        .arg("-o")
        .arg(dir.join("main"))
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let error = String::from_utf8_lossy(&built.stderr).into_owned();
    (!built.status.success()).then_some(error)
}

/// A definition whose literals carry their types compiles.
#[test]
fn a_definition_with_typed_literals_compiles() {
    let typed = "fn e() -> f32 { return (16777216.0f32 + 1.0f32) - 16777216.0f32; }";
    assert_eq!(refusal(typed), None);
}

/// An untyped literal in a compound constant expression fails to compile.
#[test]
fn seeded_an_untyped_literal_does_not_compile() {
    let untyped = "fn e() -> f32 { return (16777216.0 + 1.0f32) - 16777216.0f32; }";
    let error = refusal(untyped).expect("an untyped literal compiled");
    assert!(error.contains("carries its type"), "{error}");
}

/// One colour channel's mix, as a rule a check reads.
type Rule = fn(u8, u8, f32) -> u8;

/// The colour rule's laws: each end exact, a midpoint rounding half up, two equal
/// ends held at every fraction (an opaque alpha of 255 stays 255), and the word
/// the shader mixes equal to the four channels the Rust mixes.
fn colour_rule(rule: Rule) -> Check {
    for a in 0..=255u8 {
        for b in 0..=255u8 {
            if rule(a, b, 0.0) != a || rule(a, b, 1.0) != b {
                return Err(format!("the ends of {a} to {b} are not exact"));
            }
            let half_up = (u32::from(a) + u32::from(b)).div_ceil(2) as u8;
            if rule(a, b, 0.5) != half_up {
                return Err(format!(
                    "{a} to {b} at a half is {}, not {half_up}",
                    rule(a, b, 0.5)
                ));
            }
        }
    }
    for t in (0..=1024).map(|i| i as f32 / 1024.0) {
        if rule(255, 255, t) != 255 {
            return Err(format!(
                "an opaque alpha mixed at {t} is {}",
                rule(255, 255, t)
            ));
        }
        let (a, b) = ([3u8, 250, 128, 255], [200u8, 7, 129, 255]);
        let word = mix::exact_colour(u32::from_le_bytes(a), u32::from_le_bytes(b), t);
        let mixed = [0, 1, 2, 3].map(|i| rule(a[i], b[i], t));
        if word.to_le_bytes() != mixed {
            return Err(format!(
                "at {t} the word is {word:#x} and the channels {mixed:?}"
            ));
        }
    }
    Ok(())
}

#[test]
fn a_colour_mixes_under_one_integer_rule() {
    colour_rule(|a, b, t| a.lerp(b, t)).unwrap();
    // A colour track keeps an opaque look's alpha across its whole curve.
    for curve in CURVES {
        let track = Track {
            value: [10, 20, 30, 255],
            target: [250, 0, 99, 255],
            start: Tick(4),
            phase: Phase::from_bits(0x4000),
            ticks: 9,
            curve,
        };
        for tick in 0..20 {
            for at in [0.0, 0.3, 0.7] {
                assert_eq!(track.at(Tick(tick), at)[3], 255, "{curve:?} at {tick}");
            }
        }
    }
}

#[test]
fn seeded_colour_rules_that_break_a_law_are_refused() {
    let truncating: Rule = |a, b, t| {
        let w = mix::exact_colour_weight(t);
        ((u32::from(a) * (256 - w) + u32::from(b) * w) >> 8) as u8
    };
    let short_weight: Rule = |a, b, t| {
        let w = (t * 255.0) as u32;
        mix::exact_colour_channel(u32::from(a), u32::from(b), w) as u8
    };
    let leaking: Rule = |a, b, t| {
        let w = mix::exact_colour_weight(t);
        ((u32::from(a) * (255 - w.min(255)) + u32::from(b) * w + 128) >> 8) as u8
    };
    let dimming: Rule = |a, b, t| match t > 0.0 && t < 1.0 && t != 0.5 {
        true => a.lerp(b, t).saturating_sub(1),
        false => a.lerp(b, t),
    };
    let unreached: Rule = |a, b, t| if t >= 1.0 { a } else { a.lerp(b, t) };
    for (rule, why) in [
        (unreached, "ends"),
        (truncating, "at a half"),
        (short_weight, "at a half"),
        (leaking, "at a half"),
        (dimming, "an opaque alpha"),
    ] {
        let error = colour_rule(rule).expect_err("a seeded colour rule was not refused");
        assert!(error.contains(why), "{error}");
    }
}

mod particle {
    exact_game_core::math::shader_fns! {
        /// A particle's height `age` ticks after it was thrown.
        fn particle_height(lift: f32, fall: f32, age: u32) -> f32 {
            let t = f32(age);
            return lift * t - fall * t * t;
        }
    }
}

/// Another crate defines its own functions the same way: a particle's motion.
#[test]
fn another_definition_runs_as_rust_and_reads_as_text() {
    assert_eq!(particle::particle_height(3.0, 0.5, 4), 4.0);
    assert!(particle::TEXT.starts_with("fn particle_height"));
    assert!(particle::TEXT.contains("return lift * t - fall * t * t;"));
}
