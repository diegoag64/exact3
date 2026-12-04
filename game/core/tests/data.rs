//! The canonical encoding as the derive writes it: tags, names, the three kinds of
//! saved field, and what a changed schema decodes or refuses.

use exact_game_core::data::{decode, encode, DecodeError, Reader, Seq, Shape, Shared, Str, Wire};
use exact_game_core::math::Vec2;
use exact_game_core::*;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
enum Stance {
    Idle,
    #[data(tag = 7)]
    Guard {
        arc: f32,
    },
    Strike(u8, Entity),
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
#[data(name = "fighter")]
struct Fighter {
    at: Vec2,
    #[data(tag = 5)]
    stance: Stance,
    name: Str<12>,
    combo: Seq<u8, 4>,
    target: Option<Entity>,
    grid: [i16; 3],
}

#[derive(Clone, Debug, PartialEq, Data)]
struct Pack {
    table: Shared<Table>,
    #[data(owned)]
    items: Vec<u32>,
    #[data(owned)]
    label: String,
}

#[derive(Clone, Debug, PartialEq, Data)]
struct Table {
    #[data(owned)]
    rows: Vec<f32>,
}

components! { saved: [Fighter, Pack], resources: [Table] }

fn fighter() -> Fighter {
    let mut combo = Seq::new();
    combo.push(3).unwrap();
    combo.push(9).unwrap();
    Fighter {
        at: Vec2::new(1.5, -0.0),
        stance: Stance::Strike(
            4,
            Entity {
                index: 6,
                generation: 2,
            },
        ),
        name: Str::new("ada").unwrap(),
        combo,
        target: None,
        grid: [-1, 0, 300],
    }
}

#[test]
fn a_derived_value_round_trips_with_no_tags_on_the_wire() {
    let value = fighter();
    let bytes = encode(&value);
    // Two floats, a variant tag with a byte and an entity, a length and three bytes,
    // a count and two bytes, an absent option, three shorts.
    assert_eq!(bytes.len(), 8 + (4 + 1 + 8) + (4 + 3) + (4 + 2) + 1 + 6);
    assert_eq!(decode::<Fighter>(&bytes).unwrap(), value);
    for stance in [Stance::Idle, Stance::Guard { arc: 0.5 }] {
        assert_eq!(decode::<Stance>(&encode(&stance)).unwrap(), stance);
    }
    assert_eq!(encode(&Stance::Guard { arc: 0.0 })[..4], 7u32.to_le_bytes());
    assert_eq!(
        Fighter::ID,
        data::fnv1a(b"fighter"),
        "the id is the hash of the declared name"
    );
    let Shape::Record(record) = Fighter::shape() else {
        panic!("a struct is a record")
    };
    let tags: Vec<u32> = record.fields.iter().map(|f| f.tag).collect();
    assert_eq!(tags, [0, 5, 6, 7, 8, 9], "a tag follows the one before it");
}

#[test]
fn a_float_is_its_bits_with_one_nan_and_a_kept_negative_zero() {
    let quiet = f32::from_bits(0x7fc0_0001);
    let signalling = f32::from_bits(0xffa0_0000);
    assert_eq!(
        encode(&quiet),
        encode(&signalling),
        "every NaN is written as one"
    );
    assert_ne!(encode(&0.0f32), encode(&-0.0f32), "negative zero is kept");
    assert!(decode::<f32>(&encode(&-0.0f32)).unwrap().is_sign_negative());
    assert!(decode::<f64>(&encode(&f64::NAN)).unwrap().is_nan());
}

#[test]
fn a_bad_value_is_refused_where_it_is() {
    let mut bytes = encode(&fighter());
    bytes[8] = 3;
    assert!(matches!(
        decode::<Fighter>(&bytes),
        Err(DecodeError::UnknownVariant { tag: 3, .. })
    ));
    let long = encode(&String::from("far too long a name"));
    assert_eq!(
        decode::<Str<12>>(&long),
        Err(DecodeError::TooLong {
            capacity: 12,
            len: 19
        })
    );
    assert!(matches!(
        decode::<bool>(&[2]),
        Err(DecodeError::Invalid { at: 0, .. })
    ));
    assert!(matches!(
        decode::<u32>(&[1, 2]),
        Err(DecodeError::End { .. })
    ));
    assert!(matches!(
        decode::<u8>(&[1, 2]),
        Err(DecodeError::Invalid { at: 1, .. })
    ));
    assert!(
        decode::<Vec<u64>>(&u32::MAX.to_le_bytes()).is_err(),
        "a count is not trusted"
    );
}

#[test]
fn a_changed_schema_decodes_what_it_can_and_refuses_the_rest() {
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "Gauge")]
    struct Old {
        level: u32,
        #[data(tag = 4)]
        limit: u32,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "Gauge")]
    struct New {
        #[data(tag = 4)]
        limit: u32,
        #[data(tag = 0)]
        level: u32,
        #[data(default, tag = 9)]
        warned: bool,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "Gauge")]
    struct Wider {
        level: u64,
        #[data(tag = 4)]
        limit: u32,
    }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "Gauge")]
    struct Narrower {
        level: u32,
    }
    let bytes = encode(&Old { level: 3, limit: 8 });
    let mut wire = Wire::default();
    Old::shape().evolved(&New::shape(), 0, &mut wire).unwrap();
    let read = New::decode(&mut Reader::evolving(&bytes, &wire)).unwrap();
    assert_eq!(
        read,
        New {
            limit: 8,
            level: 3,
            warned: false
        },
        "fields are found by tag"
    );
    let reshaped = Old::shape().evolved(&Wider::shape(), 0, &mut Wire::default());
    assert!(
        matches!(reshaped, Err(DecodeError::Reshaped { .. })),
        "{reshaped:?}"
    );
    let removed = Old::shape().evolved(&Narrower::shape(), 0, &mut Wire::default());
    assert!(
        matches!(removed, Err(DecodeError::UnknownField { tag: 4, .. })),
        "{removed:?}"
    );
}

struct Camp;

impl Game for Camp {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &()) {
        let table = Table {
            rows: vec![0.5, 1.5],
        };
        w.insert_resource(table.clone());
        let table = Shared::new(table);
        for i in 0..700u32 {
            let pack = Pack {
                table: table.clone(),
                items: vec![i; 3],
                label: format!("pack {i}"),
            };
            let entity = w.spawn(pack);
            if i % 2 == 0 {
                w.insert(entity, fighter());
            }
        }
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        let tick = w.tick().0 as u32;
        for (_, mut pack) in w.query::<&mut Pack>().with::<Fighter>().iter() {
            pack.items.push(tick);
        }
        w.resource_mut::<Table>().rows.push(tick as f32);
    }
}

#[test]
fn rows_that_own_and_share_are_saved_restored_and_rolled_back() {
    let mut sim = Sim::new::<Camp>((), 2, Identity::default()).unwrap();
    sim.hold_confirmation();
    sim.step(3);
    let (checkpoint, hash) = (sim.checkpoint(), sim.hash());
    let first = sim.world().query::<&Pack>().iter().next().unwrap().0;
    sim.step(4);
    assert_eq!(sim.world().require::<Pack>(first).items.len(), 3 + 7);
    assert_eq!(sim.world().resource::<Table>().rows.len(), 2 + 7);
    let loaded = Sim::load::<Camp>(&sim.save()).unwrap();
    assert_eq!(loaded.hash(), sim.hash());
    assert_eq!(
        *loaded.world().require::<Pack>(first),
        *sim.world().require::<Pack>(first)
    );
    sim.restore(&checkpoint).unwrap();
    assert_eq!(sim.hash(), hash);
    assert_eq!(sim.hash(), sim.hash_uncached());
    assert_eq!(sim.world().require::<Pack>(first).items.len(), 3 + 3);
    assert_eq!(
        sim.world().resource::<Table>().rows.len(),
        2 + 3,
        "a resource is rolled back"
    );
    let mut opened = checkpoint.open();
    assert!(opened.lifetime() != sim.lifetime());
    assert_eq!(
        opened.confirmed_through(),
        Some(Tick(2)),
        "a new history is confirmed at its start"
    );
    opened.step(4);
    sim.step(4);
    assert_eq!(opened.hash(), sim.hash());
}

#[test]
fn reader_count_and_zero_width_sequences_are_bounded_by_input_bytes() {
    use exact_game_core::data::{Cap, Record};
    let huge = u32::MAX.to_le_bytes();
    assert!(matches!(
        Reader::new(&huge).count(),
        Err(DecodeError::Invalid { .. })
    ));

    let empty = Shape::Record(Record {
        id: 1,
        name: "",
        fields: vec![],
        retired: exact_game_core::data::Retired::default(),
    });
    for (shape, bytes) in [
        (Shape::Seq(Box::new(empty.clone()), Cap::NONE), &huge[..]),
        (Shape::Array(Box::new(empty), u32::MAX), &[][..]),
    ] {
        // An untyped skip passes a repetition of nothing in constant work;
        // every reader that would visit its items refuses it.
        assert!(shape.skip(&mut Reader::new(bytes)).is_ok());
        assert!(shape
            .render(&mut Reader::new(bytes), &mut String::new())
            .is_err());
        assert!(shape
            .first_difference(
                &mut Reader::new(bytes),
                &mut Reader::new(bytes),
                &mut Vec::new()
            )
            .is_err());
    }

    assert!(decode::<Vec<()>>(&huge).is_err());
    assert!(Vec::<()>::skip(&mut Reader::new(&huge)).is_err());
    assert!(Vec::<()>::decode(&mut Reader::new(&[1, 0, 0, 0, 0])).is_err());
    assert!(Vec::<()>::skip(&mut Reader::new(&[1, 0, 0, 0, 0])).is_err());

    let mut seq = Seq::<(), 4>::new();
    seq.push(()).unwrap();
    seq.push(()).unwrap();
    let encoded = encode(&seq);
    assert_eq!(encoded, 2u32.to_le_bytes());
    assert_eq!(decode::<Seq<(), 4>>(&encoded).unwrap(), seq);
    assert!(Seq::<(), 4>::skip(&mut Reader::new(&encoded)).is_ok());
    assert_eq!(
        decode::<Seq<(), 4>>(&huge),
        Err(DecodeError::TooLong {
            capacity: 4,
            len: u32::MAX as usize
        })
    );
    assert_eq!(
        Seq::<(), 4>::skip(&mut Reader::new(&huge)),
        Err(DecodeError::TooLong {
            capacity: 4,
            len: u32::MAX as usize
        })
    );
}
