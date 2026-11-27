//! Seeds for inputs the converter once read differently from the browser,
//! or that could exhaust the test process. Each fails on the converter
//! before its repair.

use crate::{
    seeds::{admit, fixture, refuse, CHECK},
    values::Units,
    Outcome,
};

const AHEM: &str = r#"<link rel="stylesheet" href="/fonts/ahem.css">"#;
const READY: &str = "<script>document.fonts.ready.then(()=>checkLayout('#t'))</script>";

#[test]
fn seeded_repeated_checker_calls_are_bounded_before_they_are_stored() {
    let targets = r#"<div class="t" data-expected-height="0"></div>"#.repeat(1000);
    let calls = |n: usize| {
        format!(
            "<script>{}checkLayout('.t')</script>",
            "checkLayout('.t', false);".repeat(n - 1)
        )
    };
    // Each call visits 1,000 targets and their parent: 2,000 visits a call.
    admit(&targets, &calls(32));
    refuse(&targets, &calls(33), "checker visits");
}

#[test]
fn seeded_calc_cancels_before_it_narrows() {
    admit(
        r#"<div id="t" style="width:calc(1000000px + 50.03125px - 1000000px)" data-expected-bounding-client-rect-width="51"></div>"#,
        CHECK,
    );
    // Every additive calculation over these terms is exact in f64.
    let units = Units {
        em: 16.,
        rem: 16.,
        ahem: false,
    };
    let terms = [
        ("1000000px", 1_000_000.),
        ("999999.5px", 999_999.5),
        ("50.03125px", 50.031_25),
        ("0.03125px", 0.031_25),
        ("62500em", 1_000_000.),
        ("3.5em", 56.),
    ];
    let mut accepted = 0;
    for (a, x) in terms {
        for (b, y) in terms {
            for (c, z) in terms {
                for (op1, s1) in [("+", 1.), ("-", -1.)] {
                    for (op2, s2) in [("+", 1.), ("-", -1.)] {
                        let exact: f64 = x + s1 * y + s2 * z;
                        let value = format!("calc({a} {op1} {b} {op2} {c})");
                        let Ok(px) = units.translate_length(&value, true) else {
                            assert!(exact.abs() > 1_000_000., "{value} refused");
                            continue;
                        };
                        accepted += 1;
                        assert_eq!(px, format!("{}px", exact as f32), "{value}");
                    }
                }
            }
        }
    }
    assert!(accepted >= 500, "{accepted} calculations accepted");
}

#[test]
fn seeded_every_selected_target_supplies_an_expectation() {
    let page =
        r#"<div><div class="case" data-expected-height="0"></div><div class="case"></div></div>"#;
    refuse(
        page,
        "<script>checkLayout('.case')</script>",
        "unchecked target",
    );
    admit(
        &page.replace(
            r#"class="case">"#,
            r#"class="case" data-expected-width="784">"#,
        ),
        "<script>checkLayout('.case')</script>",
    );
}

#[test]
fn seeded_titled_style_elements_are_refused() {
    refuse(
        r#"<style title="first">#t{width:20px}</style><style title="second">#t{width:40px}</style><div id="t" data-expected-width="20"></div>"#,
        CHECK,
        "stylesheet title",
    );
}

#[test]
fn seeded_an_empty_inline_needs_a_verified_face() {
    let page = |family: &str| {
        format!(
            r#"{AHEM}<pre id="t" style="font:10px/1 Ahem" data-expected-width="784">X<span style="font:100px {family}"></span></pre>"#
        )
    };
    admit(&page("Ahem"), READY);
    refuse(&page("serif"), READY, "font");
    refuse(&page("Ahem").replace("100px", "bold 100px"), READY, "font");
}

#[test]
fn seeded_arrow_parameters_end_on_their_line() {
    let page =
        r#"<meta charset="utf-8"><div id="t" style="height:20px" data-expected-height="20"></div>"#;
    let forms = [
        "window.onload = () => {checkLayout('#t');};",
        r#"window.addEventListener("load", () => {checkLayout('#t');});"#,
        "document.fonts.ready.then(() => checkLayout('#t'))",
    ];
    let (mut refused, mut admitted) = (0, 0);
    for form in forms {
        for line in ['\n', '\r', '\u{2028}', '\u{2029}'] {
            let mut variant = |from: &str, to: String| {
                assert_eq!(form.matches(from).count(), 1, "{form}");
                format!("<script>{}</script>", form.replace(from, &to))
            };
            refuse(page, &variant("() =>", format!("(){line}=>")), "script");
            refused += 1;
            admit(page, &variant("=> ", format!("=>{line}")));
            admitted += 1;
        }
    }
    assert_eq!((refused, admitted), (12, 12));
}

#[test]
fn seeded_aspect_ratio_requires_a_ratio_after_auto() {
    let tokens = ["auto", "1", "2/1", "2 / 1", "0", "1/0", "-1", "x"];
    let mut values: Vec<String> = tokens.iter().map(|t| (*t).to_owned()).collect();
    for a in tokens {
        for b in tokens {
            values.push(format!("{a} {b}"));
        }
    }
    let mut accepted = 0;
    for value in &values {
        let run = fixture(
            &format!(
                r#"<div id="t" style="width:20px;aspect-ratio:{value}" data-expected-width="20"></div>"#
            ),
            CHECK,
            crate::seeds::HARNESS,
        );
        match &run.outcome {
            Outcome::Matched => accepted += 1,
            Outcome::Unsupported(reason) => assert_eq!(reason, "value aspect-ratio", "{value}"),
            other => panic!("{value}: {other:?}"),
        }
    }
    refuse(
        r#"<div id="t" style="aspect-ratio:auto auto" data-expected-width="784"></div>"#,
        CHECK,
        "value aspect-ratio",
    );
    assert!(accepted >= 7, "{accepted} of {} accepted", values.len());
}

#[test]
fn seeded_automatic_repeat_takes_only_fixed_tracks() {
    let page = |tracks: &str| {
        format!(
            r#"<div style="display:grid;width:100px;grid-template-columns:{tracks}"><div id="t" data-expected-width="20"></div></div>"#
        )
    };
    for invalid in [
        "repeat(auto-fill, minmax(1fr, 20px))",
        "repeat(auto-fit, minmax(auto, 1fr))",
        "repeat(auto-fill, 20px) 1fr",
    ] {
        refuse(&page(invalid), CHECK, "value grid-template-columns");
    }
    for valid in [
        "repeat(auto-fill, 20px)",
        "repeat(auto-fill, minmax(20px, 1fr))",
        "repeat(auto-fill, minmax(auto, 20px))",
    ] {
        let run = fixture(&page(valid), CHECK, crate::seeds::HARNESS);
        assert!(run.outcome.state() <= 1, "{valid}: {:?}", run.outcome);
    }
}

#[test]
fn seeded_viewport_overflow_counts_reachable_edges_and_resolved_margins() {
    for page in [
        r#"<style>body{margin:0}</style><div id="t" style="height:10px;margin-bottom:200%" data-expected-height="10"></div>"#,
        r#"<style>body{margin:0}</style><div id="t" style="height:10px;margin-bottom:calc(100% + 1px)" data-expected-height="10"></div>"#,
        r#"<style>html{direction:rtl;overflow:auto}</style><div id="t" style="position:absolute;left:-20px;width:10px;height:10px" data-expected-width="10"></div>"#,
    ] {
        refuse(page, CHECK, "scrollbar geometry");
    }
    // Leftward overflow in a left-to-right document cannot be scrolled to.
    admit(
        r#"<style>html{overflow:auto}</style><div id="t" style="position:absolute;left:-20px;width:10px;height:10px" data-expected-width="10"></div>"#,
        CHECK,
    );
}

#[test]
fn seeded_checker_calls_admit_only_the_literal_grammar() {
    let page = r#"<div id="t" style="height:20px" data-expected-height="20"></div>"#;
    let (mut admitted, mut refused) = (0, 0);
    for prefix in ["", "window.", "self.", "window ."] {
        for quote in ['\'', '"', '`'] {
            for selector in ["#t", "#t, #t", "", "#t\\n"] {
                for argument in ["", ", true", ", false", ", 1", ","] {
                    for end in ["", ";", ";;", ")"] {
                        let call =
                            format!("{prefix}checkLayout({quote}{selector}{quote}{argument}){end}");
                        let run = fixture(
                            &format!(r#"<meta charset="utf-8">{page}"#),
                            &format!("<script>{call}</script>"),
                            crate::seeds::HARNESS,
                        );
                        // The browser runs one literal call that completes the harness.
                        let literal = matches!(prefix, "" | "window.")
                            && quote != '`'
                            && matches!(selector, "#t" | "#t, #t")
                            && matches!(argument, "" | ", true")
                            && matches!(end, "" | ";");
                        match run.outcome {
                            Outcome::Matched => {
                                assert!(literal, "{call} admitted");
                                admitted += 1;
                            }
                            Outcome::Unsupported(_) => {
                                assert!(!literal, "{call}: {:?}", run.outcome);
                                refused += 1;
                            }
                            other => panic!("{call}: {other:?}"),
                        }
                    }
                }
            }
        }
    }
    assert_eq!((admitted, refused), (32, 928));
}
