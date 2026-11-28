use super::{corpus::RecordedCase, Node};

/// The rule that derives the wrapper's frame. Its result is compared, and the
/// case is counted `derived`, never `matched`: the browser recorded only the
/// child.
/// Origin zero, width 400 and the authored height or the recorded child
/// bottom: `wrapper::observe`.
pub const RULE: &str = "control-wrapper rule derives #1";

/// The control matrix uses an undecorated, marginless wrapper at the origin.
/// A definite wrapper's height is authored. The other wrappers contain a
/// single in-flow child with zero margins, so their height is its recorded
/// bottom. Returns the rule when it added the wrapper's frame.
pub fn observe(case: &mut RecordedCase) -> Option<&'static str> {
    let [root, child] = case.nodes.as_slice() else {
        return None;
    };
    let [(observed, edges)] = case.expected.as_slice() else {
        return None;
    };
    if root.kind != "View"
        || !root.text.is_empty()
        || root.parent.is_some()
        || child.parent != Some(root.id)
        || *observed != child.id
        || !matches!(child.kind.as_str(), "Control" | "TextInput")
    {
        return None;
    }
    let declares = |node: &Node, name: &str| {
        node.css
            .split(';')
            .filter_map(|d| d.split_once(':'))
            .any(|(property, _)| property == name)
    };
    let height = match root.css.as_str() {
        "width:400px;height:300px;position:relative" => 300.,
        "width:400px"
        | "width:400px;display:flex"
        | "width:400px;flex-direction:column;display:flex"
        | "width:400px;display:grid" => {
            if declares(child, "position") || child.css.split(';').any(|d| d.starts_with("margin"))
            {
                return None;
            }
            let [_, Some(y), _, Some(height), ..] = edges else {
                return None;
            };
            y + height
        }
        _ => return None,
    };
    let id = root.id;
    case.expected.push((
        id,
        [Some(0.), Some(0.), Some(400.), Some(height), None, None],
    ));
    Some(RULE)
}

#[test]
fn seeded_wrapper_height_is_compared() {
    use super::{corpus::rust_case, engine, Outcome};
    let line = include_str!("../../cases/browser_controls.cases")
        .lines()
        .find(|line| line.starts_with(r#"["420/progress `width:100%` block auto""#))
        .unwrap();
    let mut case = rust_case(line);
    let recorded = engine::evaluate(&case, 0.);
    assert!(matches!(recorded, Outcome::Partial(_)));
    assert_eq!(observe(&mut case), Some(RULE));
    let derived = engine::evaluate(&case, 0.);
    assert_eq!(derived, Outcome::Matched);
    // The ledger counts the case as derived, not matched.
    let Outcome::Derived(detail) = super::with_derived(recorded.clone(), Some((RULE, derived)))
    else {
        panic!("a derived wrapper was counted as a recorded match")
    };
    assert!(detail.starts_with(RULE), "{detail}");
    case.expected.last_mut().unwrap().1[3] = Some(17.);
    let seeded = engine::evaluate(&case, 0.);
    assert_eq!(
        seeded,
        Outcome::Differs("#1 height expected 17 got 16".into())
    );
    // A derived disagreement leaves the recorded outcome in place.
    assert_eq!(
        super::with_derived(recorded.clone(), Some((RULE, seeded))),
        recorded
    );
}
