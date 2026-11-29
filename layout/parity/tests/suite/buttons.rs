//! The recorded web button resets its control font and inherits the page face.
use super::{attribution::Browser, departures, engine, generated, Node};

pub(super) fn admit_contents(
    case: &super::Case,
    inputs: &std::collections::BTreeMap<u32, super::corpus::native::Native>,
    computed: &std::collections::HashMap<u32, super::style::Computed>,
    hidden: &std::collections::HashSet<u32>,
) -> Result<(), super::Outcome> {
    use super::Outcome;
    use exact_layout::{Display, LengthValue, Position};
    use std::collections::HashMap;
    if !case.nodes.iter().any(|n| n.kind == "Pressable") {
        return Ok(());
    }
    #[derive(Clone, Copy, Default)]
    struct Scope {
        button: Option<u32>,
        columns: bool,
        items: bool,
    }
    let has_columns = computed
        .iter()
        .any(|(id, c)| !hidden.contains(id) && c.style.establishes_columns());
    let mut scopes = HashMap::<u32, Scope>::new();
    for n in &case.nodes {
        if n.parent.is_some_and(|p| hidden.contains(&p)) {
            continue;
        }
        let style = &computed[&n.id].style;
        let parent = n
            .parent
            .and_then(|p| scopes.get(&p))
            .copied()
            .unwrap_or_default();
        let button = n.kind == "Pressable" && inputs.get(&n.id).is_none_or(|data| !data.is_link());
        if hidden.contains(&n.id) {
            if button && has_columns && (parent.columns || parent.items) {
                return Err(Outcome::unsupported(
                    "hidden control in a mixed fragmented recording",
                ));
            }
            continue;
        }
        if button
            && style.establishes_columns()
            && (parent.columns
                || n.parent.is_some_and(|p| {
                    matches!(computed[&p].style.display, Display::Flex | Display::Grid)
                }))
        {
            return Err(Outcome::unsupported(
                "column button in a flex, grid or fragmented flow",
            ));
        }
        let owner = if button { Some(n.id) } else { parent.button };
        scopes.insert(
            n.id,
            Scope {
                button: owner,
                columns: parent.columns || style.establishes_columns(),
                items: parent.items || matches!(style.display, Display::Flex | Display::Grid),
            },
        );
        let Some(owner) = owner else { continue };
        let inline = matches!(
            style.display,
            Display::Inline | Display::InlineBlock | Display::InlineFlex | Display::InlineGrid
        );
        if n.text.is_empty() && !(n.id != owner && inline) {
            continue;
        }
        if !case.inherit_button_font {
            return Err(Outcome::unsupported("button-text-font"));
        }
        // The reset control supplies the strut of its own label. A nested
        // formatting context needs its own intrinsic and baseline answers.
        if n.id != owner
            && (parent.columns
                || n.parent != Some(owner)
                || style.display != Display::Block
                || !matches!(style.position, Position::Static | Position::Relative)
                || style.size != [LengthValue::Auto; 2]
                || computed[&n.id].paragraph_limit.is_some())
        {
            return Err(Outcome::unsupported(
                "button label in a nested formatting context",
            ));
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_reset_button_contents() {
    let mut browser = Browser::start().unwrap();
    let mut failures = Vec::new();
    let mut refused = 0;
    let mut hidden_seed = 0;
    for display in ["block", "flex", "grid", "none"] {
        for size in [10, 20] {
            for child in [true, false] {
                let mut case = generated::document_case();
                case.nodes
                    .push(Node::view(1, None, format!("width:150px;font-size:{size}")));
                case.nodes.push(Node {
                    id: 2,
                    parent: Some(1),
                    kind: "Pressable".into(),
                    css: format!("display:{display};width:70px;height:36px"),
                    text: if child { String::new() } else { "xx xx".into() },
                });
                if child {
                    case.nodes.push(Node {
                        id: 3,
                        parent: Some(2),
                        kind: "Text".into(),
                        css: "position:relative".into(),
                        text: "x xx".into(),
                    });
                }
                case.nodes.push(Node::view(4, Some(1), "height:9px".into()));
                let observed = browser.measure(&[departures::page(&case)]).unwrap();
                let verdict = engine::solved(&case).map(|s| {
                    for (&id, b) in &observed[0] {
                        if let Some(frame) = b.frame {
                            let actual = s.nodes[&id].0;
                            if actual[..4] != frame {
                                return Err(format!("#{id}: {frame:?} vs {actual:?}"));
                            }
                        }
                    }
                    Ok(())
                });
                if !matches!(verdict, Ok(Ok(()))) {
                    failures.push(format!("{display} {size} {child}: {verdict:?}"));
                }
                if display == "none" {
                    case.nodes[1].css = "display:block;width:70px;height:36px".into();
                    let seeded = engine::solved(&case).unwrap();
                    hidden_seed +=
                        usize::from(seeded.nodes[&4].0[1] != observed[0][&4].frame.unwrap()[1]);
                } else {
                    case.inherit_button_font = false;
                    refused += usize::from(
                        matches!(engine::solved(&case), Err(super::Outcome::Unsupported(key)) if key == "button-text-font"),
                    );
                }
            }
        }
    }
    assert_eq!((refused, hidden_seed), (12, 4));
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_button_columns() {
    let mut browser = Browser::start().unwrap();
    let mut failures = Vec::new();
    let mut lost_fit = 0;
    for width in ["auto", "92px"] {
        for count in [2, 3] {
            for children in [0, 3] {
                let mut case = generated::document_case();
                case.nodes.push(Node::view(1, None, "width:200px".into()));
                case.nodes.push(Node {
                    id: 2,
                    parent: Some(1),
                    kind: "Pressable".into(),
                    text: String::new(),
                    css: format!(
                        "width:{width};column-count:{count};column-gap:4px;padding-left:3px"
                    ),
                });
                for i in 0..children {
                    case.nodes
                        .push(Node::view(3 + i, Some(2), "width:16px;height:12px".into()));
                }
                let observed = browser.measure(&[departures::page(&case)]).unwrap();
                let verdict = engine::solved(&case).map(|s| {
                    observed[0]
                        .iter()
                        .filter_map(|(id, v)| {
                            let got = &s.nodes[id].0[..4];
                            let want = v.frame?;
                            (got != want).then(|| format!("#{id}: {got:?} != {want:?}"))
                        })
                        .collect::<Vec<_>>()
                });
                let divided = observed[0].values().any(|v| v.rects > 1);
                let agrees = if divided {
                    matches!(&verdict,Err(super::Outcome::Unsupported(s)) if s=="a box divided across columns, which the recording holds as one frame")
                } else {
                    matches!(&verdict,Ok(d) if d.is_empty())
                };
                if !divided && width == "auto" {
                    let expected_width = observed[0][&2].frame.unwrap()[2];
                    case.nodes[1].kind = "View".into();
                    let unfitted = engine::solved(&case).unwrap();
                    lost_fit += usize::from(unfitted.nodes[&2].0[2] != expected_width);
                }
                if !agrees {
                    failures.push(format!("{width} {count} {children}: {verdict:?}"));
                }
            }
        }
    }
    assert!(lost_fit >= 2, "{lost_fit} unfitted widths differed");
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_recorded_button_measurements() {
    let mut browser = Browser::with_args(&["--fixture-viewport"]).unwrap();
    let mut wrong = generated::document_case();
    wrong.nodes.push(Node::view(1, None, "width:10px".into()));
    let wrong_offer = departures::page(&wrong);
    let error = browser.measure(&[wrong_offer]).unwrap_err();
    assert!(
        error.contains("The viewport differs from the recorded offer"),
        "{error}"
    );
    let mut count = 0;
    for entry in super::corpus::inventory() {
        if !matches!(
            entry.id.as_str(),
            "browser_cases.rs/776/a text label" | "browser_controls.rs/858/1"
        ) {
            continue;
        }
        let super::corpus::Input::Rust(source) = entry.input else {
            unreachable!()
        };
        let mut case = super::corpus::rust_case(&source);
        let observed = browser.measure(&[departures::page(&case)]).unwrap();
        let actual =
            engine::solved(&case).expect("the source supplies the button's text measurement");
        for (id, fields) in &case.expected {
            let frame = observed[0][id].frame.unwrap();
            for (axis, want) in fields.iter().take(4).enumerate() {
                if let Some(want) = want {
                    assert_eq!((frame[axis], actual.nodes[id].0[axis]), (*want, *want));
                }
            }
        }
        assert!(matches!(
            engine::evaluate(&case, 0.),
            super::Outcome::Partial(_)
        ));
        case.inherit_button_font = false;
        assert_eq!(
            engine::evaluate(&case, 0.),
            super::Outcome::unsupported("button-text-font")
        );
        count += 1;
    }
    assert_eq!(count, 2);
}
