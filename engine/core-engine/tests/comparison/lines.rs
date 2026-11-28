//! Small generated flex lines in both directions, run through both engines: frames
//! are classified at each checkpoint.
use super::generated::{outcome, Tally};

/// One item, as source lines below its parent at `indent` spaces.
fn item(kind: u32, row: bool, indent: usize) -> String {
    let main = if row { "width" } else { "height" };
    let pad = " ".repeat(indent);
    let inner = " ".repeat(indent + 2);
    let line = if row { "row" } else { "column" };
    match kind {
        0 => format!("{pad}view {main}=60\n"),
        1 => format!("{pad}view {main}=60 padding=6\n"),
        2 => format!("{pad}view {main}=60 padding=5 box-sizing=\"content-box\"\n"),
        3 => format!("{pad}view {main}=50 border-width=3\n"),
        4 => format!("{pad}view {main}=\"30%\"\n"),
        5 => format!("{pad}view padding=8\n"),
        6 => format!("{pad}text \"hello wide world\"\n"),
        7 => format!("{pad}view padding=4\n{inner}text \"inner words\"\n"),
        8 => format!("{pad}view {main}=60 flex-shrink=0\n"),
        9 => format!("{pad}view {main}=60 flex-shrink=2 padding=3\n"),
        10 => format!(
            "{pad}scroll\n{inner}text \"one\"\n{inner}text \"two\"\n{inner}text \"three\"\n"
        ),
        11 => format!(
            "{pad}{line} padding=2\n{inner}view {main}=40\n{inner}view {main}=30 padding=4\n"
        ),
        12 => format!("{pad}view {main}=60 min-{main}=50\n"),
        13 => format!("{pad}button \"Go\"\n"),
        14 => format!("{pad}view {main}=60 padding=4 border-width=2 box-sizing=\"content-box\"\n"),
        _ => format!("{pad}view {main}=70 padding=10\n{inner}text \"padded\"\n"),
    }
}

const KINDS: u32 = 16;

/// A deterministic generator: one program per seed.
fn line(seed: u64) -> String {
    let mut state = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    let mut next = |n: u32| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 33) % u64::from(n)) as u32
    };
    let row = next(2) == 0;
    let count = 1 + next(6) as usize;
    // An automatic main size is written as no size at all.
    let main = match (seed >= 200, row) {
        (false, _) => [0, 0, 0, 400, 200, 40][next(6) as usize],
        (true, true) => 400,
        (true, false) => 0,
    };
    let (direction, axis, cross) = if row {
        ("row", "width", "height=100")
    } else {
        ("column", "height", "width=100")
    };
    let axis = if main == 0 {
        String::new()
    } else {
        format!(" {axis}={main}")
    };
    let padding = ["", " padding=5", " padding=3 border-width=2"]
        [next(if seed >= 200 { 2 } else { 3 }) as usize];
    let mut source = format!("component App\n  view\n    {direction}{axis} {cross}{padding}\n");
    // From seed 200 on, rows hold only boxes of known size and columns no border or
    // percentage, so that most lines are admitted.
    const FIXED: [u32; 3] = [0, 8, 13];
    const PLAIN: [u32; 13] = [0, 1, 2, 5, 6, 7, 8, 9, 10, 11, 12, 13, 15];
    for _ in 0..count {
        let kind = match (seed >= 200, row) {
            (false, _) => next(KINDS),
            (true, true) => FIXED[next(3) as usize],
            (true, false) => PLAIN[next(13) as usize],
        };
        source += &item(kind, row, 6);
    }
    source
}

#[test]
fn generated_flex_lines_lay_out_the_same_frames_in_both_engines() {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            let failures = [
                flex_lines(),
                wrapping(),
                alignment(),
                padding(),
                borders(),
                bounds(),
                item_alignment(),
                percentages(),
            ]
            .concat();
            assert!(failures.is_empty(), "{}", failures.join("\n"));
        })
        .unwrap()
        .join()
        .unwrap();
}

fn flex_lines() -> Vec<String> {
    let mut tally = Tally::default();
    for seed in 0..600 {
        let source = line(seed);
        let name = format!("{seed}\t{}", source.replace('\n', "|"));
        tally.note(&name, outcome(&source, 0));
    }
    for (width, first, second) in [(100, 80, 80), (101, 80, 70), (80, 120, 50)] {
        for (tag, axis, size) in [("row", "width", "height"), ("column", "height", "width")] {
            let source=format!("component App\n  view\n    {tag} {axis}={width} {size}=60\n      view {axis}={first}\n      view {axis}={second}\n");
            tally.note(
                &format!("shrink {tag} {width} {first} {second}"),
                outcome(&source, 0),
            );
        }
    }
    tally.check("lines", 331)
}

fn wrapping() -> Vec<String> {
    let mut tally = Tally::default();
    for (direction, axis, cross) in [("row", "width", "height"), ("column", "height", "width")] {
        for wrap in ["nowrap", "wrap", "wrap-reverse"] {
            for capacity in [45, 105, 320] {
                let source = format!("component App\n  view\n    {direction} {axis}={capacity} {cross}=100 flex-wrap=\"{wrap}\" gap=3\n      view {axis}=50 {cross}=20\n      view {axis}=50 {cross}=15\n      view {axis}=50 {cross}=10\n");
                tally.note(
                    &format!("{direction} {wrap} {capacity}"),
                    outcome(&source, 0),
                );
            }
        }
    }
    tally.check("wrapped-lines", 18)
}

fn alignment() -> Vec<String> {
    let mut tally = Tally::default();
    for direction in ["row", "column"] {
        for wrap in ["nowrap", "wrap"] {
            for justify in [
                "start",
                "end",
                "center",
                "space-between",
                "space-evenly",
                "space-around",
            ] {
                for align in ["start", "end", "center", "stretch"] {
                    let source = format!("component App\n  view\n    {direction} width=100 height=100 flex-wrap=\"{wrap}\" row-gap=3 column-gap=7 justify-content=\"{justify}\" align-items=\"{align}\" align-content=\"{align}\"\n      view width=60 height=50\n      view width=50 height=40\n      view width=20 height=20\n");
                    tally.note(
                        &format!("{direction} {wrap} {justify} {align}"),
                        outcome(&source, 0),
                    );
                }
            }
        }
    }
    for direction in ["row", "column"] {
        for wrap in ["wrap", "wrap-reverse"] {
            for align in [
                "start",
                "end",
                "flex-start",
                "flex-end",
                "normal",
                "baseline",
            ] {
                let source=format!("component App\n  view\n    {direction} width=70 height=70 flex-wrap=\"{wrap}\" align-items=\"{align}\"\n      view width=35 height=30\n      view width=35 height=20\n      view width=35 height=15\n");
                tally.note(
                    &format!("{direction} {wrap} items {align}"),
                    outcome(&source, 0),
                );
            }
        }
    }
    tally.check("alignment-lines", 120)
}

fn padding() -> Vec<String> {
    let mut tally = Tally::default();
    for direction in ["row", "column"] {
        for side in [
            "padding",
            "padding-top",
            "padding-right",
            "padding-bottom",
            "padding-left",
        ] {
            for sizing in ["border-box", "content-box"] {
                let source = format!("component App\n  view\n    {direction} width=110 height=100 {side}=4\n      view width=80 height=60 {side}=7 box-sizing=\"{sizing}\"\n      view width=60 height=60\n");
                tally.note(&format!("{direction} {side} {sizing}"), outcome(&source, 0));
            }
        }
    }
    tally.check("padded-lines", 20)
}

fn borders() -> Vec<String> {
    let mut tally = Tally::default();
    for direction in ["row", "column"] {
        for side in ["border", "border-left", "border-top"] {
            for style in ["none", "hidden", "solid", "dotted", "dashed", "inset"] {
                let source=format!("component App\n  view\n    {direction} width=100 height=100\n      view width=60 height=60 color=\"#224466\" {side}-width=4 {side}-style=\"{style}\"\n      view width=60 height=60\n");
                tally.note(&format!("{direction} {side} {style}"), outcome(&source, 0));
            }
        }
    }
    tally.check("border-lines", 36)
}

fn bounds() -> Vec<String> {
    let mut tally = Tally::default();
    for (direction, axis, cross) in [("row", "width", "height"), ("column", "height", "width")] {
        for (property, limit) in [
            ("min", "75"),
            ("max", "35"),
            ("min", "\"50%\""),
            ("max", "\"25%\""),
        ] {
            for wrap in ["nowrap", "wrap"] {
                let source = format!("component App\n  view\n    {direction} width=100 height=100 flex-wrap=\"{wrap}\"\n      view {axis}=60 {cross}=30 {property}-{axis}={limit}\n      view {axis}=60 {cross}=20\n");
                tally.note(
                    &format!("{direction} {wrap} {property}-{axis} {limit}"),
                    outcome(&source, 0),
                );
            }
        }
    }
    tally.check("bounded-lines", 16)
}

fn item_alignment() -> Vec<String> {
    let mut tally = Tally::default();
    for direction in ["row", "column"] {
        for writing in ["ltr", "rtl"] {
            for align in [
                "auto",
                "start",
                "end",
                "center",
                "flex-start",
                "flex-end",
                "stretch",
                "baseline",
            ] {
                let source=format!("component App\n  view\n    {direction} width=125 height=100 direction=\"{writing}\" align-items=\"center\"\n      view width=25 height=30 align-self=\"{align}\"\n      view width=50 height=20\n");
                tally.note(
                    &format!("{direction} {writing} {align}"),
                    outcome(&source, 0),
                );
            }
        }
    }
    tally.check("item-alignment-lines", 32)
}

fn percentages() -> Vec<String> {
    let mut tally = Tally::default();
    for direction in ["row", "column"] {
        for axis in ["width", "height"] {
            for (basis, size) in [("explicit", 200), ("automatic", 0)] {
                let dimension = if size == 0 {
                    String::new()
                } else {
                    format!(" {axis}={size}")
                };
                let line_width = if direction == "row" && axis == "height" {
                    " width=120"
                } else {
                    ""
                };
                for percent in ["25%", "33.33%", "100%"] {
                    let other = if axis == "width" {
                        "height=12"
                    } else {
                        "width=12"
                    };
                    let source = format!("component App\n  view\n    {direction}{dimension}{line_width}\n      view {axis}=\"{percent}\" {other}\n        text \"one\"\n");
                    tally.note(
                        &format!("{direction} {axis} {basis} {percent}"),
                        outcome(&source, 0),
                    );
                }
            }
        }
    }
    for direction in ["row", "column"] {
        for axis in ["width", "height"] {
            for percent in ["25%", "33.33%", "66.67%", "100%"] {
                let source = format!("component App\n  view\n    {direction} width=173 height=101\n      view {axis}=\"{percent}\"\n");
                tally.note(
                    &format!("leaf {direction} {axis} {percent}"),
                    outcome(&source, 0),
                );
            }
        }
    }
    tally.check("percentage-lines", 28)
}

#[test]
fn large_shrinking_shares_are_compared_at_their_published_precision() {
    let mut tally = Tally::default();
    for (direction, axis) in [("row", "width"), ("column", "height")] {
        for basis in [101, 32769, 262145, 1000001] {
            for count in [2, 3] {
                let mut source = format!("component App\n  view\n    {direction} {axis}={basis}\n");
                for i in 0..count {
                    let size = basis / 2 + 11 + i * 17;
                    source += &format!("      view {axis}={size}\n");
                }
                let result = outcome(&source, 0);
                if basis >= 262145 {
                    assert!(
                        matches!(&result,super::generated::Outcome::Refused(keys) if keys.contains("layout.flex-share-range"))
                    );
                }
                tally.note(&format!("{direction} {basis} {count}"), result);
            }
        }
    }
    let failures = tally.check("large-lines", 4);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
