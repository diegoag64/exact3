//! Two declarations a web page alone honours, `content-visibility` and
//! `contain-intrinsic-height`: no other host reads either, so an engine that mounts the
//! node does nothing with the value. The core admits a plan that declares one, publishes
//! what it publishes of the same plan without it, and agrees with the current engine on
//! every turn. A choice of literals is evaluated by the current engine, which the core
//! does not do for a row it reads nothing of, and is refused by name.
use super::*;

/// The property, and each value an author may write for it.
const DECLARED: [(&str, &str); 6] = [
    ("content-visibility", "visible"),
    ("content-visibility", "auto"),
    ("contain-intrinsic-height", "none"),
    ("contain-intrinsic-height", "auto 36px"),
    ("contain-intrinsic-height", "auto 0px"),
    ("contain-intrinsic-height", "auto 36.5px"),
];

/// The presses of the page's schedule: the conditional box leaves, the rows are edited
/// and moved, and the box returns.
const PRESSES: [&str; 3] = ["hide", "more", "hide"];

/// A page whose first box, conditional box and each row of a repeat carry `declaration`.
fn page(declaration: &str) -> Plan {
    let source = format!(
        r#"component App
  state rows = ["a", "b"]
  state shown = true
  action hide
    shown = not shown
  action more
    rows = ["b", "c", "a"]
  view
    column
      view height=24{declaration}
        text "head"
      if shown
        view height=24{declaration}
          text "arm"
      for row in rows key=row
        view height=24{declaration}
          text row
      button "Hide" press=hide testId="hide" width=96 height=32
      button "More" press=more testId="more" width=96 height=32
"#
    );
    contract::compile(&source).unwrap_or_else(|e| panic!("{declaration}: {e:?}"))
}

/// What the core's host holds of a page after the first `presses` of the schedule.
fn held(plan: &Plan, presses: usize) -> scene::Scene {
    let (mut core, _) = hosts(plan, false).unwrap();
    core.engine.open("/").unwrap();
    assert_eq!(core.receive(), Ok(Some(Verdict::Accepted)));
    for id in &PRESSES[..presses] {
        let found = core.engine.sync(Question::Find {
            test_id: (*id).into(),
        });
        let Ok(Answered::Node(Some(node))) = found else {
            panic!("{id}: {found:?}")
        };
        assert_eq!(core.send(Event::Press { node }).1, Verdict::Accepted);
        assert_eq!(core.receive(), Ok(Some(Verdict::Accepted)));
    }
    scene::Scene::read(&core.scene, &mut Default::default())
}

fn turns_of(plan: &Plan) -> [usize; 6] {
    let steps: Vec<_> = PRESSES.into_iter().map(Step::press).collect();
    let r = turns::alone(plan, &steps, &|core| core);
    [r.turns, r.equal, r.unit, r.summed, r.differing, r.unjudged]
}

#[test]
fn a_declaration_a_web_page_alone_honours_is_admitted_and_nothing_is_done_with_it() {
    let bare = page("");
    let bare_turns = turns_of(&bare);
    assert!(bare_turns[0] >= PRESSES.len(), "{bare_turns:?}");
    assert_eq!(bare_turns[3..], [0, 0, 0], "the page without a declaration");
    for (name, value) in DECLARED {
        let plan = page(&format!(" {name}=\"{value}\""));
        let key = format!("style.{}", name.replace('-', "_"));
        let admission = exact_core_link::admit(&plan).unwrap();
        assert!(
            admission.missing.is_empty(),
            "{name} is refused: \"{value}\" {:?}",
            admission.missing
        );
        assert_eq!(admission.used.get(&key), Some(&3), "{name}=\"{value}\"");
        for presses in 0..=PRESSES.len() {
            let published = held(&plan, presses).first_difference(&held(&bare, presses));
            assert!(
                published.is_none(),
                "{name} is published: \"{value}\" after {presses} presses, {published:?}"
            );
        }
        assert_eq!(
            turns_of(&plan),
            bare_turns,
            "{name}=\"{value}\" beside the current engine"
        );
    }
}

/// A choice of literals is a condition the current engine evaluates each time it may
/// change, and one that traps refuses its turn. The core evaluates nothing for these rows,
/// so it refuses the plan by the key of a computed style it has no unit for.
#[test]
fn a_computed_declaration_a_web_page_alone_honours_is_refused_by_name() {
    for (declaration, key) in [
        (
            " content-visibility=(shown ? \"auto\" : \"visible\")",
            "style-binding.computed",
        ),
        (
            " contain-intrinsic-height=(shown ? \"auto 36px\" : \"none\")",
            "style-binding.computed",
        ),
    ] {
        let admission = exact_core_link::admit(&page(declaration)).unwrap();
        assert!(
            admission.missing.contains_key(key),
            "{declaration}: {:?}",
            admission.missing
        );
    }
}
