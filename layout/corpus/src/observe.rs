//! Browser observations of the two writers: the user-agent style of an
//! unstyled box, and each declaration row's effect on the computed style of
//! its box and of an undeclared child.
use crate::{
    browser::Browser,
    computed,
    document::{viewport, Node},
    property::Property,
};
use exact_layout::{Direction, TextStyle};

/// The engine's computed values for every authored box, in preorder.
fn engine_rows(document: &Node) -> Vec<Vec<String>> {
    fn visit(node: &Node, direction: Direction, text: &TextStyle, rows: &mut Vec<Vec<String>>) {
        let (style, text) = node.computed(direction, text);
        rows.push(computed::engine(&style, &text));
        for child in &node.children {
            visit(child, style.writing.direction, &text, rows);
        }
    }
    let (root, text) = viewport().computed(Direction::Ltr, &TextStyle::default());
    let mut rows = Vec::new();
    visit(document, root.writing.direction, &text, &mut rows);
    rows
}

/// Every row where the engine's computed value and the browser's disagree.
fn disagreements(browser: &mut Browser, label: &str, document: &Node) -> Vec<String> {
    let names = computed::names();
    let observed = browser
        .computed(&[document], &names)
        .unwrap()
        .pop()
        .unwrap();
    let mut failures = Vec::new();
    for (index, (engine, values)) in engine_rows(document).iter().zip(&observed).enumerate() {
        let browser = computed::browser(values);
        for ((name, _), (engine, browser)) in computed::ROWS.iter().zip(engine.iter().zip(&browser))
        {
            if !computed::agree(engine, browser) {
                failures.push(format!(
                    "{label} box {index} {name}: engine {engine}, browser {browser}"
                ));
            }
        }
    }
    failures
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_user_agent_style_is_the_engine_initial_style() {
    let mut browser = Browser::start().unwrap();
    let mut document = Node::default();
    document.children.push(Node::default());
    let failures = disagreements(&mut browser, "unstyled", &document);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_ahem_line_and_baseline_match_at_every_generator_font_size() {
    use crate::{
        engine::{read, Reading},
        geometry::compare,
    };
    use exact_layout::{AlignItems, Display};
    // A 16 px line at `line-height: normal` is exactly one em in the browser.
    let mut line = Node::default();
    line.children.push(Node {
        text: "X".into(),
        ..Node::default()
    });
    // Baseline alignment places each item by its rounded ascent.
    let mut baselines = Node::default()
        .with(Property::Display(Display::Flex))
        .with(Property::AlignItems(AlignItems::Baseline));
    for size in [40, 0, 1, 4, 5, 6, 8, 10, 13, 16, 20] {
        baselines.children.push(Node {
            text: "X".into(),
            ..Node::default().with(Property::FontSize(size))
        });
    }
    let mut browser = Browser::start().unwrap();
    let expected = browser.capture(&[&line, &baselines]).unwrap();
    assert_eq!(expected[0][1].unwrap().rect[3], 1024, "{:?}", expected[0]);
    for (document, expected) in [&line, &baselines].into_iter().zip(&expected) {
        let Ok(Reading::Frames(actual)) = read(document) else {
            panic!("engine did not lay out the control")
        };
        assert_eq!(compare(expected, &actual), None, "{expected:?}\n{actual:?}");
    }
}

/// A box with the declaration and an undeclared child, so both the declared
/// and the inherited or initial value are compared.
fn declared(property: &Property) -> Node {
    let mut document = Node::default().with(property.clone());
    document.children.push(Node::default());
    document
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_each_declaration_row_is_observed_in_both_writers() {
    use crate::generate::{generate, Set};
    use std::collections::BTreeMap;
    let mut browser = Browser::start().unwrap();
    let unstyled = engine_rows(&declared(&Property::Order(0)))[0].clone();
    let mut failures = Vec::new();
    // Each row's sample changes the browser's computed style and the engine's,
    // in the same rows.
    for property in Property::samples() {
        let document = declared(&property);
        let label = format!("{:?}", property.declaration());
        failures.extend(disagreements(&mut browser, &label, &document));
        let engine = &engine_rows(&document)[0];
        if engine == &unstyled {
            failures.push(format!("{label} changes no engine row"));
        }
    }
    // Every declaration the generator and the reducer write.
    fn collect(node: &Node, rows: &mut BTreeMap<String, Property>) {
        for property in &node.properties {
            let mut pending = vec![property.clone()];
            while let Some(p) = pending.pop() {
                pending.extend(p.simpler());
                rows.insert(format!("{:?}", p.declaration()), p);
            }
        }
        for child in &node.children {
            collect(child, rows);
        }
    }
    let mut rows = BTreeMap::new();
    for set in [Set::Development, Set::HeldOut] {
        for seed in set.seeds() {
            collect(&generate(seed), &mut rows);
        }
    }
    assert!(rows.len() > 300, "{} declarations", rows.len());
    for (label, property) in &rows {
        failures.extend(disagreements(&mut browser, label, &declared(property)));
    }
    println!(
        "observed {} rows and {} declarations",
        Property::samples().len(),
        rows.len()
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_one_and_twenty_nine_percent_read_exactly_as_the_engine_holds_them() {
    use crate::property::Size;
    let mut browser = Browser::start().unwrap();
    let names = computed::names();
    let row = names.iter().position(|name| *name == "width").unwrap();
    let observed: Vec<(u16, String)> = [1, 29]
        .into_iter()
        .map(|p| {
            let document = declared(&Property::Width(Size::Percent(p)));
            let values = browser
                .computed(&[&document], &names)
                .unwrap()
                .pop()
                .unwrap();
            (p, computed::browser(&values[0])[row].clone())
        })
        .collect();
    assert_eq!(
        computed::percentage_failures(computed::written_percentage, &observed),
        Vec::<String>::new()
    );
    // The same comparison refuses the nearest binary fraction.
    assert_eq!(
        computed::percentage_failures(computed::binary_fraction_percentage, &observed).len(),
        4
    );
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_observation_refuses_a_row_written_to_another_field() {
    use crate::property::Size;
    // The declaration says `height`; the engine writer wrote `width`.
    let mut browser = Browser::start().unwrap();
    let written = declared(&Property::Height(Size::Px(9)));
    let names = computed::names();
    let observed = browser
        .computed(&[&written], &names)
        .unwrap()
        .pop()
        .unwrap();
    let browser_rows = computed::browser(&observed[0]);
    let engine = &engine_rows(&declared(&Property::Width(Size::Px(9))))[0];
    let differing: Vec<_> = computed::ROWS
        .iter()
        .zip(engine.iter().zip(&browser_rows))
        .filter(|(_, (e, b))| !computed::agree(e, b))
        .map(|((name, _), _)| *name)
        .collect();
    assert_eq!(differing, ["width", "height"]);
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_scroll_extent_controls_fix_the_rounding_and_overflow_direction() {
    use crate::{
        engine::{browser_pixels, overflow_directions},
        property::{Length, Size},
    };
    let mut browser = Browser::start().unwrap();
    // Just below, at and just above half a pixel, at three box positions.
    let mut documents = Vec::new();
    for position in [0, 16, 32] {
        for fraction in [31, 32, 33] {
            let mut document = Node::default()
                .with(Property::Width(Size::Px(5)))
                .with(Property::MarginLeft(Length::Units(position)));
            document.children.push(
                Node::default()
                    .with(Property::Width(Size::Units(6400 + fraction)))
                    .with(Property::Height(Size::Px(1))),
            );
            documents.push((document, browser_pixels(i32::from(6400 + fraction))));
        }
    }
    let nodes: Vec<_> = documents.iter().map(|(d, _)| d).collect();
    for (frames, (_, expected)) in browser.capture(&nodes).unwrap().iter().zip(&documents) {
        assert_eq!(frames[0].unwrap().scroll[0], *expected, "{frames:?}");
    }
    assert_eq!(
        documents.iter().map(|d| d.1).collect::<Vec<_>>()[..3],
        [100, 101, 101]
    );
    assert_eq!(
        direction_control(&mut browser, overflow_directions),
        (0, 12)
    );
}

/// A child overflowing a 100 × 50 flex container in each direction, flex
/// direction, wrap and overflow: the count of documents whose browser extents
/// are not the rule's reading of the browser's own rectangles, and of those
/// the rule reverses.
fn direction_control(
    browser: &mut Browser,
    rule: fn(&exact_layout::BoxStyle) -> (bool, bool),
) -> (usize, usize) {
    use crate::{
        engine::browser_pixels,
        property::{Length, Size},
    };
    use exact_layout::{FlexDirection as FD, FlexWrap as FW, Overflow};
    let mut documents = Vec::new();
    for direction in [Direction::Ltr, Direction::Rtl] {
        for flow in [FD::Row, FD::RowReverse, FD::Column, FD::ColumnReverse] {
            for wrap in [FW::Nowrap, FW::WrapReverse] {
                for overflow in [Overflow::Visible, Overflow::Hidden] {
                    let mut document = Node::default()
                        .with(Property::Display(exact_layout::Display::Flex))
                        .with(Property::Direction(direction))
                        .with(Property::FlexDirection(flow))
                        .with(Property::FlexWrap(wrap))
                        .with(Property::Overflow(overflow))
                        .with(Property::Width(Size::Px(100)))
                        .with(Property::Height(Size::Px(50)))
                        .with(Property::MarginLeft(Length::Px(200)))
                        .with(Property::MarginTop(Length::Px(200)));
                    document.children.push(
                        Node::default()
                            .with(Property::Width(Size::Px(150)))
                            .with(Property::Height(Size::Px(80)))
                            .with(Property::FlexShrink(crate::property::Factor(0))),
                    );
                    documents.push(document);
                }
            }
        }
    }
    let nodes: Vec<_> = documents.iter().collect();
    let (mut wrong, mut reversed) = (0, 0);
    for (frames, document) in browser.capture(&nodes).unwrap().iter().zip(&documents) {
        let (style, _) = document.computed(Direction::Ltr, &TextStyle::default());
        let (leftward, upward) = rule(&style);
        let [rx, ry, rw, rh] = frames[0].unwrap().rect;
        let [cx, cy, cw, ch] = frames[1].unwrap().rect;
        let x = if leftward {
            rx + rw - cx.min(rx)
        } else {
            (cx + cw).max(rx + rw) - rx
        };
        let y = if upward {
            ry + rh - cy.min(ry)
        } else {
            (cy + ch).max(ry + rh) - ry
        };
        reversed += usize::from(leftward != (style.writing.direction == Direction::Rtl) || upward);
        wrong += usize::from(frames[0].unwrap().scroll != [x, y].map(browser_pixels));
    }
    (wrong, reversed)
}

#[test]
#[ignore = "requires the pinned browser and font"]
fn browser_direction_control_refuses_a_rule_that_ignores_flex_reversal() {
    let mut browser = Browser::start().unwrap();
    let direction_only =
        |s: &exact_layout::BoxStyle| (s.writing.direction == Direction::Rtl, false);
    assert_eq!(direction_control(&mut browser, direction_only), (12, 0));
    let always = |s: &exact_layout::BoxStyle| {
        let (x, y) = crate::engine::overflow_directions(&{
            let mut hidden = s.clone();
            hidden.overflow = [exact_layout::Overflow::Hidden; 2];
            hidden
        });
        (x, y)
    };
    assert_eq!(direction_control(&mut browser, always).0, 12);
}
