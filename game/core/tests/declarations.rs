//! Declaration contracts exercised through the tools and presentation interfaces.
#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
use exact_game_core::authoring::{self, Node, Sort};
use exact_game_core::data::encode;
#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
use exact_game_core::data::{Seq, Str};
use exact_game_core::*;

#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
macro_rules! declared {
    ($module:ident, $cap:literal) => {
        mod $module {
            use super::*;
            #[derive(Clone, Copy, Default, Data)]
            #[data(name = "declarations.Resource")]
            pub struct ResourceNotes {
                #[data(default, unit = "ticks")]
                pub delay: u32,
                pub labels: Seq<Str<$cap>, 1>,
            }
            components! { resources: [ResourceNotes] }
            pub struct Scene<const MODE: u8, const DROP: bool = false>;
            impl<const MODE: u8, const DROP: bool> Game for Scene<MODE, DROP> {
                type Args = ();
                fn registration() -> Registration {
                    let declared = list();
                    #[cfg(debug_assertions)]
                    let declared = if DROP {
                        let original = &declared.resources[0];
                        let entry = ResourceEntry {
                            short: original.name,
                            about: data::About::plain,
                            ..ResourceEntry::of::<ResourceNotes>(original.name, original.short)
                        };
                        Box::leak(Box::new(List {
                            id: declared.id,
                            name: declared.name,
                            path: declared.path,
                            columns: declared.columns,
                            looks: declared.looks,
                            resources: Box::leak(vec![entry].into_boxed_slice()),
                            cues: declared.cues,
                            deadlines: declared.deadlines,
                        }))
                    } else {
                        declared
                    };
                    let r = Registration::new().list(declared);
                    match MODE {
                        1 => r.computed::<ResourceNotes, ()>(|_| panic!("no construction")),
                        2 => r.supplied::<ResourceNotes>(|_, _| panic!("no resolution")),
                        _ => r,
                    }
                }
                fn setup(_: &mut World, _: &()) {
                    panic!("no world construction");
                }
                fn tick(_: &mut World, _: &Input, _: &()) {}
            }
        }
    };
}
#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
declared!(small, 2);
#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
declared!(large, 3);

#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
fn metadata<const MODE: u8, const DROP: bool>(property: &str) {
    let d = authoring::describe::<small::Scene<MODE, DROP>, ()>().unwrap();
    let c = d
        .columns
        .iter()
        .find(|c| c.name == "declarations.Resource")
        .unwrap();
    assert_eq!(
        c.sort,
        if MODE == 0 {
            Sort::Resource
        } else {
            Sort::Content
        }
    );
    let Node::Record(_, names, _, fields) = &d.nodes[c.node.unwrap() as usize] else {
        panic!("record")
    };
    let labels = &d.nodes[fields[1].node as usize];
    let ok = match property {
        "names" => c.short == "ResourceNotes" && names[0] == "ResourceNotes",
        "default" => fields[0].defaulted && fields[0].default == encode(&0u32),
        "unit" => fields[0].unit == "ticks",
        "capacities" => {
            matches!(labels, Node::Seq { item, cap: Some(1) } if d.nodes[*item as usize] == Node::Str(Some(2)))
        }
        "digest" => {
            let mut other = authoring::describe::<large::Scene<MODE, DROP>, ()>().unwrap();
            // The two declarations differ only in capacity after their list's module is aligned.
            other.lists.clone_from(&d.lists);
            d.digest() != other.digest()
        }
        _ => unreachable!(),
    };
    assert!(ok, "resource mode {MODE} loses {property}: short={:?}, names={names:?}, fields={fields:?}, labels={labels:?}", c.short);
}

#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
#[test]
fn resource_declarations_reach_the_description() {
    for property in ["names", "default", "unit", "capacities", "digest"] {
        metadata::<0, false>(property);
        metadata::<1, false>(property);
        metadata::<2, false>(property);
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_metadata_dropped_at_the_registry_is_refused() {
    for property in ["names", "default", "unit", "capacities", "digest"] {
        for check in [
            metadata::<0, true>,
            metadata::<1, true>,
            metadata::<2, true>,
        ] {
            let panic = std::panic::catch_unwind(|| check(property)).unwrap_err();
            let message = panic.downcast_ref::<String>().unwrap();
            assert!(message.contains(&format!("loses {property}:")), "{message}");
        }
    }
}

#[derive(Clone, Copy, Data)]
struct Inner {
    hp: u32,
}
#[derive(Clone, Copy, Data)]
enum Choice {
    Named { hp: u32 },
    Other { armor: u32 },
    Tuple(u32),
    Empty,
}
#[derive(Clone, Copy, Data)]
struct Nested {
    maybe: Option<Inner>,
    choice: Choice,
}
#[derive(Clone, Copy, Data)]
struct ResourceNested(Nested);
components! { saved: [Nested], resources: [ResourceNested] }
impl PagedResource for ResourceNested {
    fn paged_hash(&self, _: bool) -> u64 {
        let mut hash = data::Hasher::new();
        hash.bytes(&encode(self));
        hash.finish()
    }
    fn paged_difference(&self, other: &Self) -> Option<PagedDifference> {
        let mut field = Vec::new();
        let (a, b) = Self::shape()
            .first_difference(
                &mut data::Reader::new(&encode(self)),
                &mut data::Reader::new(&encode(other)),
                &mut field,
            )
            .unwrap()?;
        Some(PagedDifference { field, a, b })
    }
}
struct Shapes<const PAGED: bool = false>;
impl<const PAGED: bool> Game for Shapes<PAGED> {
    type Args = ();
    fn registration() -> Registration {
        let r = Registration::new().list(list());
        if PAGED {
            r.paged::<ResourceNested>()
        } else {
            r
        }
    }
    fn setup(w: &mut World, _: &()) {
        let value = Nested {
            maybe: Some(Inner { hp: 1 }),
            choice: Choice::Named { hp: 1 },
        };
        w.spawn(value);
        w.insert_resource(ResourceNested(value));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
fn named_path<const PAGED: bool>(resource: bool, variant: bool) {
    let mut sim = Sim::new::<Shapes<PAGED>>((), 1, Identity::default()).unwrap();
    let retained = sim.checkpoint().open();
    let before = sim.save();
    let change = |v: &mut Nested| {
        if variant {
            v.choice = Choice::Named { hp: 2 };
        } else {
            v.maybe.as_mut().unwrap().hp = 2;
        }
    };
    sim.edit(|w| {
        if resource {
            change(&mut w.resource_mut::<ResourceNested>().0);
        } else {
            w.query::<&mut Nested>().for_each(|mut v| change(&mut v));
        }
    });
    let difference = first_difference(&before, &sim.save()).unwrap().unwrap();
    assert_eq!(
        retained.first_difference(&sim).unwrap().unwrap(),
        difference
    );
    assert_eq!((&*difference.a, &*difference.b), ("1", "2"));
    let description = difference.describe(&Shapes::<PAGED>::registration());
    let path = if variant {
        "choice.Named.hp"
    } else {
        "maybe.hp"
    };
    assert!(description.contains(path), "missing {path}: {description}");
}
#[test]
fn options_and_enum_payloads_name_their_fields() {
    for resource in [false, true] {
        for variant in [false, true] {
            named_path::<false>(resource, variant);
            named_path::<true>(resource, variant);
        }
    }
}

fn path_receipt(shape: data::Shape, a: &[u8], b: &[u8], wanted: &str) {
    let mut path = Vec::new();
    let found = shape
        .first_difference(
            &mut data::Reader::new(a),
            &mut data::Reader::new(b),
            &mut path,
        )
        .unwrap();
    assert_eq!(found, Some(("1".into(), "2".into())));
    assert_eq!(shape.path_names(&path), wanted, "difference path");
}

fn path_of<T: data::Data>(a: T, b: T, wanted: &str) {
    path_receipt(T::shape(), &encode(&a), &encode(&b), wanted);
}

#[test]
#[cfg(debug_assertions)]
#[should_panic(expected = "difference path")]
fn seeded_variant_tag_dropped_before_comparison_is_refused() {
    let data::Shape::Enum(mut shape) = Choice::shape() else {
        unreachable!()
    };
    let payload = shape.variants.remove(0);
    let flattened = data::Shape::Record(data::Record {
        id: shape.id,
        name: shape.name,
        fields: payload.fields,
        retired: data::Retired::default(),
    });
    // The boundary double erases the variant from both schema and wire value.
    path_receipt(
        flattened,
        &encode(&Choice::Named { hp: 1 })[4..],
        &encode(&Choice::Named { hp: 2 })[4..],
        "Named.hp",
    );
}

#[test]
fn nested_options_sequences_and_unnamed_payloads_keep_their_context() {
    path_of(
        Some(Some(Inner { hp: 1 })),
        Some(Some(Inner { hp: 2 })),
        "hp",
    );
    path_of(
        [Choice::Empty, Choice::Named { hp: 1 }],
        [Choice::Empty, Choice::Named { hp: 2 }],
        "1.Named.hp",
    );
    path_of(
        vec![Choice::Other { armor: 1 }, Choice::Named { hp: 1 }],
        vec![Choice::Other { armor: 1 }, Choice::Named { hp: 2 }],
        "1.Named.hp",
    );
    // A tuple payload keeps its numeric field name; a unit variant has no payload.
    path_of(Choice::Tuple(1), Choice::Tuple(2), "Tuple.0");
    let mut path = Vec::new();
    assert_eq!(
        Choice::shape()
            .first_difference(
                &mut data::Reader::new(&encode(&Choice::Empty)),
                &mut data::Reader::new(&encode(&Choice::Named { hp: 1 })),
                &mut path,
            )
            .unwrap(),
        Some(("Empty".into(), "Named".into()))
    );
    assert!(path.is_empty(), "a variant change names the enum itself");
}

#[cfg(debug_assertions)]
mod warnings {
    use super::*;
    #[derive(Clone, Copy, Data)]
    struct Changing(u32);
    components! { resources: [Changing] }
    struct Scene;
    impl Game for Scene {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(w: &mut World, _: &()) {
            w.insert_resource(Changing(0));
        }
        fn tick(w: &mut World, _: &Input, _: &()) {
            w.resource_mut::<Changing>().0 += 1;
        }
        fn present(w: &Read, p: &mut Present, _: &Settings) {
            let value = w.resource::<Changing>().0;
            p.global(|_| {
                assert!(value < u32::MAX);
            });
        }
    }
    #[test]
    #[ignore = "finding 6: authored reads need locations carried through core/src/read.rs and core/src/present.rs"]
    fn outside_warning_names_the_authored_read() {
        let mut sim = Sim::new::<Scene>((), 1, Identity::default()).unwrap();
        for _ in 0..3 {
            sim.present(&Settings::default());
            sim.step(1);
        }
        let warnings = sim.warnings();
        let warning = warnings
            .iter()
            .find(|w| w.kind == WarningKind::PresentOutside)
            .unwrap();
        let line = include_str!("declarations.rs")
            .lines()
            .position(|s| s.contains("let value = w.resource::<Changing>()"))
            .unwrap()
            + 1;
        assert_eq!(warning.at.file(), file!());
        assert_eq!(warning.at.line() as usize, line);
    }
}
