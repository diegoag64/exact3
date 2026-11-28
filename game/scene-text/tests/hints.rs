use exact_game_core::authoring::{describe, Node};
use exact_game_core::*;
use exact_game_scene_text::{check, Desc};

#[derive(Clone, Copy, Default, Data)]
struct Daylight {
    #[hint(0.0..=8.0, step = 0.1, group = "sun")]
    #[data(default)]
    sun: f32,
    #[hint(colour)]
    colour: [f32; 3],
    #[hint(angle)]
    angle: f32,
}
authored! { Listed { params: [], tables: [], looks: [Daylight] } }
struct Picture;
impl Game for Picture {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

fn hints(desc: &Desc) {
    let fields: Vec<_> = desc
        .description
        .nodes
        .iter()
        .filter_map(|node| {
            if let Node::Hint {
                extent,
                step,
                group,
                kind,
                ..
            } = node
            {
                Some((extent, step, group.as_str(), kind.as_str()))
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        fields,
        [
            (&Some([0.0, 8.0]), &Some(0.1), "sun", ""),
            (&None, &None, "", "colour"),
            (&None, &None, "", "angle")
        ]
    );
}

#[test]
fn fields_carry_each_hint_once_without_constraining_their_values() {
    let d = describe::<Picture, Listed>().unwrap();
    let desc = Desc::read(&d.export()).unwrap();
    hints(&desc);
    let verdict = check(
        &desc,
        &[(
            "light.scene".into(),
            "looks of Daylight\n  clear { sun: 12.0, colour: [1.0, 0.5, 0.2], angle: 0.5 }\n"
                .into(),
        )],
    );
    assert!(verdict.diagnostics.is_empty(), "{:?}", verdict.diagnostics);
}

#[test]
#[cfg(debug_assertions)]
fn seeded_dropped_and_duplicated_hints_are_refused() {
    for duplicate in [false, true] {
        let mut d = describe::<Picture, Listed>().unwrap();
        let at = d
            .nodes
            .iter()
            .position(|n| matches!(n, Node::Hint { .. }))
            .unwrap();
        if duplicate {
            d.nodes.push(d.nodes[at].clone());
        } else if let Node::Hint { group, .. } = &mut d.nodes[at] {
            group.clear();
        }
        let desc = Desc::read(&d.export()).unwrap();
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| hints(&desc))).is_err());
    }
}
