//! The schema sidecar: every name a delivery erases has an entry by its id, and two
//! names, or two shapes, under one id are refused where the sidecar is written.
//! Each `seeded_` case runs the same acceptance over the writer as it was.
use super::{key, sidecar, Names};
use exact_game_core::data::{Field, Record, Shape};
use exact_game_core::{Data, Game, InputEvent, Registration};
use exact_game_web_fixture::{Args, Drift};

type Written = Result<Vec<(String, &'static str)>, String>;
type Writer = fn(&Registration, &[Shape]) -> Written;

fn written(names: Result<Names, String>) -> Written {
    names.map(|n| n.into_iter().map(|(k, (name, _))| (k, name)).collect())
}

fn now(registration: &Registration, more: &[Shape]) -> Written {
    written(sidecar(registration, more))
}

/// The writer as it was: the names of saved shapes alone, pairs sorted and deduplicated.
fn shapes_alone(registration: &Registration, more: &[Shape]) -> Written {
    fn walk(s: &Shape, out: &mut Vec<(String, &'static str)>) {
        match s {
            Shape::Record(r) => {
                out.push((key(r.id), r.name));
                r.fields.iter().for_each(|f| walk(&f.shape, out));
            }
            Shape::Enum(e) => {
                out.push((key(e.id), e.name));
                for v in &e.variants {
                    out.push((format!("{}/{}", key(e.id), v.tag), v.name));
                    v.fields.iter().for_each(|f| walk(&f.shape, out));
                }
            }
            Shape::Array(item, _) | Shape::Option(item) | Shape::Seq(item, _) => walk(item, out),
            _ => {}
        }
    }
    let mut out = vec![];
    for list in registration.lists() {
        list.columns
            .iter()
            .filter_map(|c| (c.kind)(64).shape())
            .for_each(|s| walk(&s, &mut out));
        list.resources
            .iter()
            .for_each(|r| walk(&(r.shape)(), &mut out));
    }
    more.iter().for_each(|s| walk(s, &mut out));
    out.sort();
    out.dedup();
    Ok(out)
}

/// What a delivery of the fixture erases, found from its registration entry by entry:
/// each one the writer leaves out or names otherwise.
fn covers(write: Writer) -> Vec<String> {
    let registration = Drift::registration();
    let written = write(&registration, &[Args::shape(), InputEvent::shape()]).unwrap();
    let mut erased: Vec<(u64, &str)> = vec![];
    for list in registration.lists() {
        erased.push((list.id.0, list.name));
        erased.extend(list.columns.iter().map(|c| (c.id, c.name)));
        erased.extend(list.looks.iter().map(|l| (l.id, l.name)));
        erased.extend(list.resources.iter().map(|r| (r.id, r.name)));
    }
    assert!(
        erased.iter().any(|(_, n)| *n == "Sprite"),
        "the fixture draws the `Sprite` look"
    );
    let found = |(id, name): &(u64, &str)| written.iter().any(|(k, n)| *k == key(*id) && n == name);
    erased
        .iter()
        .filter(|e| !found(e))
        .map(|(_, n)| n.to_string())
        .collect()
}

#[test]
fn every_registered_name_a_delivery_erases_has_an_entry_by_its_id() {
    assert_eq!(covers(now), Vec::<String>::new());
}

#[test]
fn seeded_a_writer_of_saved_shapes_alone_is_refused() {
    let missing = covers(shapes_alone);
    assert!(missing.iter().any(|n| n == "Sprite"), "{missing:?}");
}

mod one {
    use exact_game_core::Data;
    #[derive(Clone, Copy, Data)]
    #[data(name = "twin")]
    pub struct Twin {
        pub x: u32,
    }
}
mod two {
    use exact_game_core::Data;
    #[derive(Clone, Copy, Data)]
    #[data(name = "twin")]
    pub struct Twin {
        pub y: f32,
    }
}
#[derive(Clone, Copy, Data)]
struct Pair {
    a: one::Twin,
    b: two::Twin,
}

/// One id under two names, nested in a record.
fn renamed() -> Shape {
    let record = |name| {
        Shape::Record(Record {
            id: 7,
            name,
            fields: vec![],
            retired: exact_game_core::data::Retired::default(),
        })
    };
    let field = |tag, shape| Field {
        tag,
        name: "f",
        shape,
        default: None,
    };
    Shape::Record(Record {
        id: 8,
        name: "outer",
        fields: vec![field(0, record("left")), field(1, record("right"))],
        retired: exact_game_core::data::Retired::default(),
    })
}

/// Each case of two names, or two shapes, under one id that the writer does not refuse
/// with the instruction.
fn refuses_twins(write: Writer) -> Vec<String> {
    let mut failures = vec![];
    for (case, shape) in [("two shapes", Pair::shape()), ("two names", renamed())] {
        match write(&Registration::new(), &[shape]) {
            Err(refused) if refused.contains("#[data(name = \"…\")]") => {}
            other => failures.push(format!("{case}: {other:?}")),
        }
    }
    failures
}

#[test]
fn two_names_or_two_shapes_under_one_id_are_refused_where_the_sidecar_is_written() {
    assert_eq!(refuses_twins(now), Vec::<String>::new());
}

#[test]
fn seeded_a_writer_that_keeps_both_is_refused() {
    assert_eq!(refuses_twins(shapes_alone).len(), 2);
}
