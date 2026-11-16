//! The style table against the browser. Cases are generated from the table:
//! every printed row, at each representative value of its printer, authored in
//! a Contract fixture and lowered by the real build. The hourly comparison
//! (`web/tests/styles-browser.test.mjs`) sets each generated element beside a
//! literal reference rule in Chrome and compares every computed property and
//! the boxes; its verdicts are recorded in `web/tests/styles-chrome.json`. This
//! blocking slice holds the build's output to those recorded verdicts.

use super::styles::{disposition, Disposition, Printer, STYLES};
use exact_kernel::StyleId;
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::Path};

/// One row at one value: the authored attribute and the literal CSS it means.
pub(crate) struct Case {
    pub style: StyleId,
    pub css: &'static str,
    pub authored: String,
    pub reference: String,
}

impl Case {
    pub fn key(&self) -> String {
        format!("{}={}", self.style.name(), self.authored)
    }
    /// Declarations both elements carry, so the row under test is observable.
    fn base(&self) -> Vec<(String, String)> {
        let mut base = vec![];
        if self.css != "display" {
            base.push(("display".into(), "\"flex\"".into()));
        }
        if self.css != "position" {
            base.push(("position".into(), "\"relative\"".into()));
        }
        if let Some(side) = self
            .css
            .strip_prefix("border-")
            .and_then(|s| s.strip_suffix("-width"))
        {
            base.push((format!("border-{side}-style"), "\"solid\"".into()));
        }
        base
    }
}

fn quoted(values: &[&str]) -> Vec<(String, String)> {
    values
        .iter()
        .map(|v| (format!("\"{v}\""), v.to_string()))
        .collect()
}

/// The representative values of a printer, as `(authored, reference CSS)`.
fn values(id: StyleId, printer: Printer) -> Vec<(String, String)> {
    let pairs = |p: &[(&str, &str)]| {
        p.iter()
            .map(|(a, r)| (a.to_string(), r.to_string()))
            .collect()
    };
    match printer {
        Printer::Keyword | Printer::Bits => quoted(id.enum_names()),
        Printer::Color if id == StyleId::AccentColor => {
            quoted(&["#ff0000", "rgb(0 128 0 / 50%)", "auto"])
        }
        Printer::Color => quoted(&[
            "#ff0000",
            "rgb(0 128 0 / 50%)",
            "light-dark(#fff4d6, #40351c)",
            "transparent",
            "currentcolor",
        ]),
        Printer::Number => pairs(&[("0", "0"), ("1", "1"), ("2.5", "2.5"), ("700", "700")]),
        Printer::Px => pairs(&[
            ("0", "0px"),
            ("3", "3px"),
            ("1.5", "1.5px"),
            ("\"1rem\"", "1rem"),
            ("\"2em\"", "2em"),
        ]),
        Printer::Length => pairs(&[
            ("12", "12px"),
            ("\"50%\"", "50%"),
            ("\"auto\"", "auto"),
            ("\"1.5rem\"", "1.5rem"),
            ("\"10vw\"", "10vw"),
        ]),
        Printer::LineHeight => pairs(&[
            ("1.5", "1.5"),
            ("\"20px\"", "20px"),
            ("\"normal\"", "normal"),
        ]),
        Printer::Text => quoted(&["squircle", "bevel round", "superellipse(3)"]),
        Printer::FontStack => quoted(&["Georgia, serif", "monospace", "system-ui"]),
    }
}

pub(crate) fn cases() -> Vec<Case> {
    STYLES
        .iter()
        .flat_map(|&(style, css, printer)| {
            values(style, printer)
                .into_iter()
                .map(move |(authored, reference)| Case {
                    style,
                    css,
                    authored,
                    reference,
                })
        })
        .collect()
}

/// What the build did with one case.
#[derive(Debug, PartialEq)]
pub(crate) enum Outcome {
    /// The case element's emitted `style` attribute.
    Generated(String),
    /// The web refused it, with the refusal.
    Refused(String),
    /// The compiler refused the authored value: not a question for the web.
    Unauthorable(String),
}

/// Every case through one build of one fixture; a refused case is set aside
/// and the rest built again, so one run reports every refusal.
pub(crate) fn lower(cases: &[Case]) -> (Vec<Outcome>, String) {
    let temp = std::env::temp_dir().join(format!(
        "exact-styles-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&temp);
    std::fs::create_dir_all(&temp).unwrap();
    let hello = repository().join("apps/hello/app.json");
    std::fs::copy(hello, temp.join("app.json")).unwrap();
    let mut outcomes: Vec<Option<Outcome>> = cases.iter().map(|_| None).collect();
    let page = loop {
        let mut source = String::from("component Styles\n  view\n    column\n");
        let mut lines = BTreeMap::new();
        for (index, case) in cases
            .iter()
            .enumerate()
            .filter(|(i, _)| outcomes[*i].is_none())
        {
            lines.insert(source.lines().count() + 1, index);
            let base: String = case
                .base()
                .iter()
                .map(|(n, v)| format!(" {n}={v}"))
                .collect();
            source.push_str(&format!(
                "      view{base} {}={} testId=\"c{index}\"\n        text \"Ag gA\"\n        view width=10 height=10\n",
                case.css, case.authored
            ));
        }
        std::fs::write(temp.join("app.contract"), &source).unwrap();
        let out = temp.join("site");
        let _ = std::fs::remove_dir_all(&out);
        let result = crate::build(&crate::Build {
            app: temp.clone(),
            out: out.clone(),
            development: false,
            fragment: None,
        });
        if result.exit_code == 0 {
            break std::fs::read_to_string(out.join("index.html")).unwrap();
        }
        for finding in &result.findings {
            let line = finding.range.as_ref().map(|r| r.line);
            let index = line
                .and_then(|line| lines.range(..=line).next_back())
                .map(|(_, i)| *i);
            let index =
                index.unwrap_or_else(|| panic!("a refusal outside every case: {finding:?}"));
            outcomes[index] = Some(if finding.id == "web.static-required" {
                Outcome::Refused(finding.message.clone())
            } else {
                Outcome::Unauthorable(finding.message.clone())
            });
        }
    };
    let _ = std::fs::remove_dir_all(&temp);
    let outcomes = outcomes
        .into_iter()
        .enumerate()
        .map(|(index, outcome)| {
            outcome.unwrap_or_else(|| Outcome::Generated(style_of(&page, index)))
        })
        .collect();
    (outcomes, page)
}

fn style_of(page: &str, index: usize) -> String {
    let at = page
        .find(&format!("data-testid=\"c{index}\""))
        .expect("each case is emitted");
    let rest = &page[at..page[at..].find('>').map(|end| at + end).unwrap()];
    let style = rest.split(" style=\"").nth(1).unwrap_or("\"");
    let style = &style[..style.find('"').unwrap_or(style.len())];
    style
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// The repository root; the census compiles this module from its own crate.
fn repository() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|p| p.join("apps/hello/app.json").is_file())
        .unwrap()
}

fn recorded() -> Value {
    let path = repository().join("web/tests/styles-chrome.json");
    std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(json!({"cases": {}}))
}

/// Why `outcome` does not hold to the browser's recorded verdict for `key`.
fn verdict(key: &str, outcome: &Outcome, recorded: &Value) -> Option<String> {
    let entry = &recorded["cases"][key];
    match outcome {
        Outcome::Unauthorable(_) => None,
        Outcome::Refused(why) => Some(format!("{key}: refused: {why}")),
        Outcome::Generated(css) if entry.is_null() => {
            Some(format!("{key}: `{css}` has no browser verdict"))
        }
        Outcome::Generated(css) if entry["generated"] != css.as_str() => Some(format!(
            "{key}: `{css}` is not the `{}` the browser compared",
            entry["generated"].as_str().unwrap_or("")
        )),
        Outcome::Generated(_) if entry["same"] != true => {
            Some(format!("{key}: the browser found {}", entry["differs"]))
        }
        Outcome::Generated(_) => None,
    }
}

#[test]
fn every_printed_row_holds_to_the_browsers_recorded_verdict() {
    let cases = cases();
    let (outcomes, _) = lower(&cases);
    let recorded = recorded();
    let failures: Vec<_> = cases
        .iter()
        .zip(&outcomes)
        .filter_map(|(c, o)| verdict(&c.key(), o, &recorded))
        .collect();
    assert!(
        failures.is_empty(),
        "{} of {} cases differ:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

#[test]
fn every_row_the_web_does_not_print_says_why() {
    let silent: Vec<_> = StyleId::ALL.iter().filter(|id| matches!(disposition(**id), Disposition::Behaviour(w) | Disposition::NotYet(w) if w.trim().is_empty())).map(|id| id.name()).collect();
    assert!(silent.is_empty(), "not printed, and no reason: {silent:?}");
}

/// The four seeds: each mutates a printed declaration as a wrong table row would,
/// and the recorded verdict refuses it. The browser comparison runs the same seeds.
pub(crate) const SEEDS: &[(&str, &str, &str, &str)] = &[
    (
        "a wrong CSS name",
        "background_color=\"#ff0000\"",
        "background-color:",
        "background-colour:",
    ),
    (
        "a dropped unit",
        "border_width_top=1.5",
        "border-top-width:1.5px",
        "border-top-width:1.5",
    ),
    (
        "two corners swapped",
        "border_radius_top_left=12",
        "border-top-left-radius:",
        "border-top-right-radius:",
    ),
    (
        "a keyword for the wrong property",
        "justify_content=\"center\"",
        "justify-content:center",
        "align-items:center",
    ),
];

#[test]
fn seeded_style_mutations_are_refused_by_the_recorded_verdict() {
    let recorded = recorded();
    for (seed, key, from, to) in SEEDS {
        let css = recorded["cases"][key]["generated"]
            .as_str()
            .unwrap_or_else(|| panic!("{seed}: {key} is recorded"));
        assert!(css.contains(from), "{seed}: `{css}` prints `{from}`");
        assert!(
            verdict(key, &Outcome::Generated(css.into()), &recorded).is_none(),
            "{seed}: unmutated passes"
        );
        let mutated = Outcome::Generated(css.replacen(from, to, 1));
        assert!(
            verdict(key, &mutated, &recorded).is_some(),
            "{seed}: refused"
        );
    }
}

/// Writes the cases, their outcomes, the seeds and the emitted page for the
/// browser comparison to `$EXACT_STYLES_CASES`.
#[test]
#[ignore = "run by web/tests/styles-browser.test.mjs"]
fn styles_cases_for_the_browser() {
    let cases = cases();
    let (outcomes, page) = lower(&cases);
    let rows: Vec<_> = cases.iter().zip(&outcomes).enumerate().map(|(index, (case, outcome))| {
        let (generated, refused, unauthorable) = match outcome {
            Outcome::Generated(css) => (Some(css.as_str()), None, None),
            Outcome::Refused(why) => (None, Some(why.as_str()), None),
            Outcome::Unauthorable(why) => (None, None, Some(why.as_str())),
        };
        let base: String = case.base().iter().map(|(n, v)| format!("{n}:{};", v.trim_matches('"'))).collect();
        json!({"key": case.key(), "testid": format!("c{index}"), "style": case.style.name(), "reference": format!("{base}{}:{};", case.css, case.reference), "generated": generated, "refused": refused, "unauthorable": unauthorable})
    }).collect();
    let unprinted: Vec<_> = StyleId::ALL
        .iter()
        .filter_map(|id| match disposition(*id) {
            Disposition::Behaviour(why) => Some(json!({"style": id.name(), "behaviour": why})),
            Disposition::NotYet(why) => Some(json!({"style": id.name(), "not_yet": why})),
            Disposition::Print(..) => None,
        })
        .collect();
    let seeds: Vec<_> = SEEDS
        .iter()
        .map(|(seed, key, from, to)| json!({"seed": seed, "key": key, "from": from, "to": to}))
        .collect();
    let path =
        std::env::var("EXACT_STYLES_CASES").expect("EXACT_STYLES_CASES names the output file");
    let out = json!({"cases": rows, "unprinted": unprinted, "seeds": seeds, "page": page});
    std::fs::write(path, serde_json::to_vec(&out).unwrap()).unwrap();
}
