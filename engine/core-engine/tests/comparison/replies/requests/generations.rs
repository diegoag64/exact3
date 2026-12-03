use super::*;

const STATE: &str = r#"component App
  state mode = "a"
  action set(v: string)
    mode = v
  view
    column
      text "set" input=set testId="set"
"#;
const ARMS: &str = r#"      if mode == "a"
        text "A"
      if mode == "b"
        text "B"
      if mode == "c"
        text "C" testId="last"
"#;
const OPTION: &str = r#"      if mode != "empty"
        match (mode == "a" ? some(mode) : none)
          case some(v)
            text v
          case none
            text "other"
"#;
const KEYED: &str = r#"      for id in (mode == "empty" ? [] : (mode == "both" ? ["a","b"] : [mode])) key=id
        text id
"#;
const ROUTE: &str = r#"routes nav
  home "/"
  item "/b"
  info "/c"
  blank "/empty"
component App
  view
    column
      text "stable"
      if top(nav).name == "home"
        text "A"
      if top(nav).name == "item"
        text "B"
      if top(nav).name == "info"
        text "C"
"#;

/// The scene's tree of handles, each by its ordinal: which nodes are kept and which made,
/// and which took an id another held.
fn handles(receipt: &Receipt) -> Vec<(u32, String)> {
    (receipt.scene.scene.properties.iter())
        .filter(|((_, field), _)| matches!(field.as_str(), "roots" | "children" | "id of"))
        .map(|((node, _), listed)| (*node, listed.to_string()))
        .collect()
}

/// The generation the last node in display order is published at, as its engine numbers
/// it.
fn last_generation<E: Engine + Deadlines>(carrier: &Carrier<E>) -> u32 {
    let scene = &carrier.host.scene;
    let mut last = *scene.tables().roots.last().unwrap();
    while let Some(child) = scene.item(last).unwrap().children.last() {
        last = *child;
    }
    scene.item(last).unwrap().node.generation
}

/// What two host checks read of a generation as a number, kept of each engine alone: a
/// first mount with nothing released is 1, and a node mounted after a release is above 1.
/// The checks run on the current engine (`apple/tool/tests/navigation/field_turn.rs`,
/// `rebound_field_delivers_its_generation_in_release`, and the alert suite's
/// `holdPriorGeneration`, `apple/tool/tests/alerts/Checks.swift`); the core keeps both.
#[test]
fn a_first_mount_is_one_and_a_mount_after_a_release_is_above_one() {
    let f = fixture(&format!("{STATE}{ARMS}"));
    let (a, b) = hosts(&f.plan, false).unwrap();
    let mut core = Carrier::new(a, Calls::take_calls);
    let mut current = Carrier::new(b, |_| Vec::new());
    let mut observed = Vec::new();
    for input in [
        Input::Open("/"),
        Input::Type("set", "b"),
        Input::Type("set", "c"),
    ] {
        let a = handles(&step(&mut core, input.clone()));
        let b = handles(&step(&mut current, input.clone()));
        assert_eq!(a, b, "{input:?}");
        observed.push([last_generation(&core), last_generation(&current)]);
    }
    println!("the last node's generation, core and current: {observed:?}");
    assert_eq!(observed[..2], [[1, 1], [1, 1]]);
    assert!(observed[2].iter().all(|g| *g > 1), "{observed:?}");
}

/// Three edits drawn from four choices, for each of separate conditional arms, an option
/// match, keyed rows and route arms: 256 schedules, each a turn and a take at every edit.
/// The two engines keep and remake the same nodes on every one, and each seed of
/// identity is refused on every schedule it acts in.
#[test]
fn drawn_mount_sequences_agree_after_every_turn_and_take() {
    use scene::Seed;
    let mut failures = Vec::new();
    for seed in [
        Seed::None,
        Seed::Remade,
        Seed::Kept,
        Seed::Renumbered,
        Seed::Republished,
        Seed::Reused,
    ] {
        let (mut acted, mut differing) = (0, 0);
        for (name, source, values) in [
            ("if", format!("{STATE}{ARMS}"), ["a", "b", "c", "empty"]),
            (
                "option",
                format!("{STATE}{OPTION}"),
                ["a", "b", "c", "empty"],
            ),
            (
                "keyed",
                format!("{STATE}{KEYED}"),
                ["a", "b", "both", "empty"],
            ),
            ("route", ROUTE.into(), ["/", "/b", "/c", "/empty"]),
        ] {
            let f = fixture(&source);
            for (x, y, z) in values
                .iter()
                .flat_map(|x| values.iter().map(move |y| (x, y)))
                .flat_map(|(x, y)| values.iter().map(move |z| (*x, *y, *z)))
            {
                let (mut a, b) = hosts(&f.plan, false).unwrap();
                a.identities.seed = seed;
                let mut core = Carrier::new(a, Calls::take_calls);
                let mut current = Carrier::new(b, |_| Vec::new());
                let edits = [x, y, z].map(|v| {
                    if name == "route" {
                        Input::Open(v)
                    } else {
                        Input::Type("set", v)
                    }
                });
                let mut first = None;
                for (n, input) in std::iter::once(Input::Open("/")).chain(edits).enumerate() {
                    let a = step(&mut core, input.clone());
                    let b = step(&mut current, input.clone());
                    let (left, right) = (handles(&a), handles(&b));
                    if (left != right || a.scene.published != b.scene.published) && first.is_none()
                    {
                        let edits = &[x, y, z][..n];
                        first = Some(format!("{edits:?}: core {left:?}, current {right:?}"));
                    }
                }
                let seeded = core.host.identities.acted > 0;
                acted += usize::from(seeded);
                differing += usize::from(first.is_some());
                // Without a seed no schedule differs; with one, exactly those it acts in.
                if first.is_some() != seeded {
                    failures.push(format!("{seed:?} {name} {first:?}"));
                }
            }
        }
        println!("{seed:?}: acted in {acted} of 256 schedules, {differing} differ");
        assert!(seed == Seed::None || acted > 0, "{seed:?} never acted");
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
