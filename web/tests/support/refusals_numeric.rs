//! Arithmetic consumers crossed with press and reply publication.
use super::*;

const OPERATORS: &[(&str, &str)] = &[
    ("add", "1e308 + (1 - D) * 1e308"),
    ("sub", "-1e308 - (1 - D) * 1e308"),
    ("mul", "1e308 * (2 - D)"),
    ("div", "10 / D"),
    ("negative-div", "-10 / D"),
    ("nan-div", "0 / D"),
    ("rem", "10 % D"),
    ("neg", "-(10 / D)"),
];

pub fn product() -> Vec<Case> {
    let mut out = vec![];
    for &(operator, expression) in OPERATORS {
        for family in ["active", "resource", "mutation"] {
            for destination in ["write", "derive", "text", "key", "condition", "argument"] {
                for mode in ["press", "reply"] {
                    if family == "active"
                        && (mode == "reply" || !["write", "derive", "text"].contains(&destination))
                    {
                        continue;
                    }
                    if family == "resource"
                        && ["write", "argument"].contains(&destination)
                        && mode == "reply"
                    {
                        continue;
                    }
                    if family != "mutation" && destination == "argument" {
                        continue;
                    }
                    let mut source = match family {
                        "active" => ACTIVE,
                        "resource" => RESOURCE,
                        _ => MUTATION,
                    }
                    .to_string();
                    let (slot, list) = if family == "mutation" {
                        ("landed", "list")
                    } else {
                        ("n", "feed")
                    };
                    source =
                        source.replace("  state n = 1e308", "  state n = 0\n  state divisor = 1");
                    let denominator =
                        if mode == "reply" && !["write", "argument"].contains(&destination) {
                            format!("(({list}.length - 1) * ({list}.length - 1))")
                        } else {
                            "divisor".into()
                        };
                    let value = expression.replace('D', &denominator);
                    let bad = expression.replace('D', "(divisor - 1)");
                    let trip = match destination {
                        "write" => format!("{slot} = {bad}"),
                        "argument" => format!("send sent = probe({bad})"),
                        _ => "divisor = 0".into(),
                    };
                    source = source
                        .replace("    n = n + n", &format!("    {trip}"))
                        .replace("    landed = landed + 1 / 0", &format!("    {trip}"));
                    if ["write", "argument"].contains(&destination) {
                        let follow = if destination == "write" {
                            format!("landed = {value}")
                        } else {
                            format!("send sent = probe({value})")
                        };
                        source = source.replace(
                            "    landed = landed + 1 / divisor",
                            &format!("    {follow}"),
                        );
                    }
                    let mut extra = String::new();
                    match destination {
                        "derive" => {
                            source = source.replace("  action bump", &format!("  derive probe = {value}\n  action bump"));
                            extra = "      text `${probe}` testId=\"probe\"\n".into();
                        }
                        "text" => extra = format!("      text `${{{value}}}` testId=\"probe\"\n"),
                        "key" => source = source.replace("key=entry.id", &format!("key={value}")).replace("key=note.id", &format!("key={value}")),
                        "condition" => extra = format!("      if {value} == {value}\n        text \"yes\" testId=\"probe\"\n      else\n        text \"no\" testId=\"probe\"\n"),
                        "argument" => source = format!("source probe(n: number) as shape Note\n  url \"https://feed.example/probe/{{n}}\"\n\n{source}"),
                        _ => {}
                    }
                    if destination == "argument" {
                        source = source.replace(
                            "  mutation saved",
                            "  mutation sent as shape Note\n  mutation saved",
                        );
                    }
                    source = source.replace(
                        "      button press=blow",
                        &format!("{extra}      button press=blow"),
                    );
                    let two = || rows(&[("a", "One"), ("b", "Two")]);
                    let mut steps = vec![];
                    if family == "active" {
                        steps.extend([press("blow"), press("bump")]);
                    } else if mode == "reply" && ["write", "argument"].contains(&destination) {
                        steps.extend([
                            reply(0, two()),
                            press("lock"),
                            press("save"),
                            reply(1, body(r#"{"id":"a","title":"Saved"}"#)),
                            Step::Again { ticket: 1 },
                            press("bump"),
                            press("refresh"),
                            reply(3, two()),
                        ]);
                    } else {
                        if mode == "press" {
                            steps.extend([reply(0, two()), press("blow")]);
                        } else {
                            steps.extend([
                                reply(0, rows(&[("a", "Only")])),
                                Step::Again { ticket: 0 },
                            ]);
                        }
                        steps.extend([press("bump"), press("refresh"), reply(1, two())]);
                    }
                    out.push(Case {
                        name: format!("numeric-{family}-{destination}-{operator}-{mode}"),
                        family,
                        refusal: "arithmetic consumer at publication",
                        source,
                        ids: if family == "active" {
                            vec!["n", "probe"]
                        } else {
                            vec![
                                slot,
                                "probe",
                                "count",
                                "pending",
                                "failed",
                                "error",
                                "row-a",
                                "row-b",
                                "saved-value",
                                "saved-pending",
                            ]
                        },
                        steps,
                    });
                }
            }
        }
    }
    for (name, body) in [
        ("snapshot", "n = 2\n    n = previous + previous"),
        ("overwritten", "n = n + n\n    n = 2"),
    ] {
        let template = if name == "snapshot" {
            ACTIVE
                .replace("action blow", "action blow(previous: number)")
                .replace("press=blow ", "press=blow(n) ")
        } else {
            ACTIVE.into()
        };
        out.push(Case {
            name: format!("repeated-write-{name}"),
            family: "active",
            refusal: "repeated writes validate before publication",
            source: template.replace("n = n + n", body),
            ids: vec!["n"],
            steps: vec![press("blow"), press("bump")],
        });
    }
    for (family, template) in [
        ("active", ACTIVE),
        ("resource", RESOURCE),
        ("mutation", MUTATION),
    ] {
        let source = template
            .replace("n = n + n", "n = 2")
            .replace("n = n + 1", "n = 3")
            .replace("landed = landed + 1 / divisor", "landed = 1")
            .replace("landed = landed + 1 / 0", "landed = 2")
            .replace("landed = landed + 1", "landed = 3")
            .replace(
                "  action bump",
                if family == "mutation" {
                    "  action unused\n    landed = landed * landed\n  action bump"
                } else {
                    "  action unused\n    n = n * n\n  action bump"
                },
            );
        let mut steps = vec![press("blow"), press("bump")];
        if family != "active" {
            steps.push(reply(0, rows(&[("a", "One"), ("b", "Two")])));
        }
        out.push(Case {
            name: format!("no-arithmetic-{family}"),
            family,
            refusal: "unused arithmetic ships no guard",
            source,
            ids: vec!["n", "landed", "count"],
            steps,
        });
    }
    out
}

/// Hold the intended stimulus too: a comparison cannot bless an inert case.
pub fn check(case: &Case, frames: &[Json]) {
    let destination = case.name.split('-').nth(2).unwrap();
    let reply = case.name.ends_with("-reply");
    let continuation = reply && ["write", "argument"].contains(&destination);
    let index = if continuation {
        4
    } else if reply || case.family == "active" {
        1
    } else {
        2
    };
    let refused = ["write", "derive", "key", "argument"].contains(&destination);
    let verdict = if refused && (!reply || continuation) {
        "CommitRefused"
    } else {
        "Accepted"
    };
    assert_eq!(
        frames[index]["verdict"], verdict,
        "{} must exercise {destination}",
        case.name
    );
    if reply && ["derive", "key"].contains(&destination) {
        assert_eq!(
            frames[index]["texts"]["failed"], "true",
            "{} must fail its resource",
            case.name
        );
        assert_eq!(frames[index]["texts"]["count"], "0");
    }
}
