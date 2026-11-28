//! LLP 1183.004 §8, lane 1: the acceptance cases 1, 3 to 7, each with the seeds
//! it refuses. Case 2 is `refusals.rs`.

mod common;

use common::*;
use exact_game_core::authoring::{describe, Description};
use exact_game_core::data::{encode, fnv1a, Data, Hasher, Seq, Str};
use exact_game_core::math::{Pose, Quat, Vec2, Vec3};
use exact_game_core::{Entity, Identity, Sim, Transform};
#[cfg(debug_assertions)]
use exact_game_scene_text::{check_seeded, Seed};
use exact_game_scene_text::{Checked, Hole, PartKind, Verdict};

fn field_scene() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../fixtures/lantern-field/content/field.scene"
    );
    std::fs::read_to_string(path).expect("Lantern Field's scene")
}

fn bytes(c: &Checked) -> &[u8] {
    assert!(c.holes.is_empty(), "no hole in {c:?}");
    &c.bytes
}

/// Case 1: Lantern Field's scene, its durations in seconds, passes against the
/// description its build exports, and its keeper is the world's own keeper.
#[test]
fn case_1_lantern_field_passes() {
    use exact_game_collide::{Collider, Shape};
    use exact_game_lantern_field::{Keeper, Lantern};
    use exact_game_physics_kinematic::Character;
    let v = one(&lantern_field(), "content/field.scene", &field_scene());
    assert_eq!(v.report(), "", "Lantern Field's scene is refused");
    let field = v
        .parts
        .iter()
        .find(|p| p.name == "field")
        .expect("the scene");
    let keeper = field
        .entities
        .iter()
        .find(|e| e.key.as_deref() == Some("keeper"))
        .expect("keeper");
    let mut character = Character::new(0.42, 0.84).in_plane(Vec3::Z);
    character.touches = 1;
    let collider = Collider::new(Shape::Capsule {
        radius: 0.42,
        half_height: 0.0,
    });
    let expected = [
        encode(&Keeper { lanterns_relit: 0 }),
        encode(&Transform(Pose::IDENTITY)),
        encode(&collider.on(2).touches(4)),
        encode(&character),
    ];
    let found: Vec<&[u8]> = keeper.components.iter().map(|(_, c)| bytes(c)).collect();
    assert_eq!(
        found,
        expected.iter().map(Vec::as_slice).collect::<Vec<_>>()
    );
    let lantern = v
        .parts
        .iter()
        .find(|p| p.name == "lantern")
        .expect("the prefab");
    let fuel = &lantern.entities[0].components[0].1;
    assert_eq!(
        bytes(fuel),
        encode(&Lantern {
            fuel: 6000,
            beside: 0
        })
    );
    let tuning = v
        .parts
        .iter()
        .find(|p| p.kind == PartKind::Table)
        .expect("the table");
    let row = exact_game_lantern_field::authored::Tuning {
        round: 10_800,
        relight: 30,
        bell_cooldown: 240,
        bell_radius: 8.0,
        sense_radius: 13.0,
    };
    assert_eq!(bytes(&tuning.rows[0].1), encode(&row));
}

const POSE: &str = "scene s\n  entity a\n    Placed { pose: { translation: (1, 2, 3) } }\n";

/// Case 3: a `Pose` with no rotation checks to the identity's bytes, which the
/// description holds; a field left out with no default is `K-field-missing`.
#[test]
fn case_3_defaults_from_the_description() {
    let desc = probe();
    let v = one(&desc, "p.scene", POSE);
    assert_eq!(v.report(), "");
    let pose = Pose {
        translation: Vec3::new(1.0, 2.0, 3.0),
        ..Pose::IDENTITY
    };
    assert_eq!(bytes(&component(&v, "s", "a")), encode(&Placed { pose }));
    assert_ne!(encode(&Quat::default()), encode(&Quat::IDENTITY));
    let v = one(
        &desc,
        "p.scene",
        "scene s\n  entity a\n    Timed { tint: #102030 }\n",
    );
    let ids: Vec<&str> = v.diagnostics.iter().map(|d| d.fault.id).collect();
    assert_eq!(ids, ["K-field-missing"]);
    let v = one(
        &desc,
        "p.scene",
        "scene s\n  entity a\n    Timed { wait: 2t, tint: #102030 }\n",
    );
    let timed = Timed {
        wait: 2,
        tint: [0x10, 0x20, 0x30, 255],
        extra: 0,
    };
    assert_eq!(bytes(&component(&v, "s", "a")), encode(&timed));
}

/// Case 3: what the engine writes, and a look, are not a scene's to write.
#[test]
fn case_3_engine_columns_and_looks_are_not_writable() {
    let desc = probe();
    for (component, why) in [
        ("Links", "written by the engine"),
        ("Derived", "written by the engine"),
        ("Glow 3", "a look"),
        ("WorldPose", "derived"),
    ] {
        let v = one(
            &desc,
            "w.scene",
            &format!("scene s\n  entity a\n    {component}\n"),
        );
        let d = &v.diagnostics;
        assert_eq!(d.len(), 1, "{component}: {}", v.report());
        assert_eq!(d[0].fault.id, "K-not-writable", "{component}");
        assert!(
            d[0].fault.message.contains(why),
            "{component}: {}",
            d[0].fault.message
        );
    }
}

/// Case 3: a bare value where an option stands is refused, and `none`,
/// `some(none)` and `some(some(@x))` check to three values.
#[test]
fn case_3_nested_options() {
    let desc = probe();
    let write = |target: &str| {
        let text = format!(
            "scene s\n  entity x\n  entity a\n    Probe {{ target: {target}, tags: [], maybe: none, choice: Off }}\n"
        );
        one(&desc, "o.scene", &text)
    };
    let bare = write("@x");
    assert_eq!(bare.diagnostics.len(), 1, "{}", bare.report());
    assert_eq!(bare.diagnostics[0].fault.id, "K-value-kind");
    let values: Vec<Checked> = ["none", "some(none)", "some(some(@x))"]
        .iter()
        .map(|t| {
            let v = write(t);
            assert_eq!(v.report(), "", "{t}");
            component(&v, "s", "a")
        })
        .collect();
    let probe = |target| Probe {
        target,
        ..Probe::default()
    };
    assert_eq!(values[0].bytes, encode(&probe(None)));
    assert_eq!(values[1].bytes, encode(&probe(Some(None))));
    let set = encode(&probe(Some(Some(Entity {
        index: 0,
        generation: 0,
    }))));
    assert_eq!(values[2].bytes, [&set[..2], &set[10..]].concat());
    assert_eq!(
        values[2].holes,
        [Hole::Ref {
            path: vec![0, 0, 0],
            to: Some("x".into())
        }]
    );
    assert!(values[0] != values[1] && values[1] != values[2] && values[0] != values[2]);
}

fn capacity(v: &Verdict) -> Vec<String> {
    v.diagnostics
        .iter()
        .filter(|d| d.fault.id == "K-capacity")
        .map(|d| d.fault.at.clone())
        .collect()
}

const OVER: &str = "scene s
  entity a
    Probe { target: none, tags: [\"abc\"], maybe: some(\"abc\"), choice: Word { text: \"abc\" } }
";

/// Case 4: a string over its capacity at any depth is refused with the path to
/// its node.
fn case_4(v: &Verdict) {
    let at = "scene s > a > Probe";
    let expected = [".tags[0]", ".maybe.some", ".choice.Word.text"].map(|p| format!("{at}{p}"));
    assert_eq!(capacity(v), expected, "{}", v.report());
}

#[test]
fn case_4_capacity_at_every_depth() {
    case_4(&one(&probe(), "c.scene", OVER));
    let v = one(&probe(), "c.scene", "scene s\n  entity a\n    Probe { target: none, tags: [\"a\", \"b\"], maybe: none, choice: Off }\n");
    assert_eq!(capacity(&v), ["scene s > a > Probe.tags"]);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_4_capacity_at_the_field_alone_is_refused() {
    let v = check_seeded(
        &probe(),
        &[("c.scene".into(), OVER.into())],
        Seed::CapacityAtField,
    );
    assert!(std::panic::catch_unwind(|| case_4(&v)).is_err());
}

/// Case 4: a `Str<8>` parameter filling a `Str<4>` is `K-param`.
#[test]
fn case_4_parameter_wider_than_its_place() {
    let text = "prefab tag(Label)\n  entity\n    Named { label: $name }\n";
    let v = one(&probe(), "p.scene", text);
    let ids: Vec<&str> = v.diagnostics.iter().map(|d| d.fault.id).collect();
    assert_eq!(ids, ["K-param"], "{}", v.report());
    let text = "prefab tag(Spot)\n  entity\n    Probe { target: $target, tags: [], maybe: none, choice: Off }\n";
    assert_eq!(one(&probe(), "p.scene", text).report(), "");
}

const K4: &str = "scene s
  entity room
    entity light
  use lamp lamp.1

prefab lamp
  entity
    entity room
      entity light
";

fn case_5(v: &Verdict) {
    assert_eq!(v.report(), "");
    let s = v.parts.iter().find(|p| p.name == "s").expect("s");
    assert_eq!(
        s.paths,
        ["room", "light", "lamp.1", "lamp.1/room", "lamp.1/light"]
    );
    let lamp = v.parts.iter().find(|p| p.name == "lamp").expect("lamp");
    assert_eq!(lamp.paths, ["room", "light"]);
}

/// Case 5: K4's example: a path has one segment per include, never a parent's.
#[test]
fn case_5_paths_by_include() {
    case_5(&one(&probe(), "k.scene", K4));
    assert_eq!(fnv1a(b"light"), fnv1a("light".as_bytes()));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_5_parent_in_path_is_refused() {
    let v = check_seeded(
        &probe(),
        &[("k.scene".into(), K4.into())],
        Seed::ParentInPath,
    );
    assert!(std::panic::catch_unwind(|| case_5(&v)).is_err());
}

const TWICE: &str = "scene s
  entity room
    entity light
  entity light
";

/// Case 5: a second `light` anywhere in `s`, at any depth, is `K-key-twice`; and
/// `@room/light` is `K-ref`, nearest `light`.
#[test]
fn case_5_keys_and_references() {
    let v = one(&probe(), "k.scene", TWICE);
    let ids: Vec<&str> = v.diagnostics.iter().map(|d| d.fault.id).collect();
    assert_eq!(ids, ["K-key-twice"]);
    let text = format!("{K4}\nscene t\n  entity room\n    entity light\n  entity a\n    Aim {{ at: @room/light }}\n");
    let v = one(&probe(), "k.scene", &text);
    assert_eq!(v.diagnostics.len(), 1, "{}", v.report());
    let fault = &v.diagnostics[0].fault;
    assert_eq!(
        (fault.id, fault.nearest.as_deref()),
        ("K-ref", Some("light"))
    );
    let through =
        format!("{K4}\nscene t\n  use lamp lamp.2\n  entity a\n    Aim {{ at: @lamp.2/light }}\n");
    assert_eq!(one(&probe(), "k.scene", &through).report(), "");
}

#[cfg(debug_assertions)]
#[test]
fn seeded_5_keys_unique_per_level_are_refused() {
    let v = check_seeded(
        &probe(),
        &[("k.scene".into(), TWICE.into())],
        Seed::KeysPerLevel,
    );
    assert!(v.diagnostics.is_empty(), "the seed misses the second key");
}

#[test]
fn colliding_keys_share_an_id() {
    assert_eq!(
        fnv1a(COLLIDING[0].as_bytes()),
        fnv1a(COLLIDING[1].as_bytes())
    );
    assert_eq!(fnv1a(COLLIDING[0].as_bytes()), 0x32bb_e697_57f0_e641);
}

fn timed(wait: &str) -> Verdict {
    let text = format!("scene s\n  entity a\n    Timed {{ wait: {wait}, tint: #000000 }}\n");
    one(&probe(), "t.scene", &text)
}

/// Case 6: `0.01s` at 60 Hz names `0t` and `1t`; a unitless duration is refused.
#[test]
fn case_6_durations() {
    let v = timed("0.01s");
    let fault = &v.diagnostics[0].fault;
    assert_eq!((v.diagnostics.len(), fault.id), (1, "K-unit"));
    assert_eq!(fault.expected, "`0t` or `1t`");
    assert_eq!(timed("300").diagnostics[0].fault.id, "K-unit");
    for (written, ticks) in [("300t", 300u32), ("5s", 300), ("250ms", 15), ("0.5s", 30)] {
        let v = timed(written);
        let expected = Timed {
            wait: ticks,
            ..Timed::default()
        };
        assert_eq!(
            bytes(&component(&v, "s", "a"))[..4],
            encode(&expected)[..4],
            "{written}"
        );
    }
}

/// `f32`s whose shortest form, rounded first to `f64`, lands on a midpoint and
/// then on the other neighbour; and ordinary values of both types.
/// The one `f32` whose shortest form moves when read through `f64`, found by a
/// search of every finite `f32`.
const DOUBLE_ROUNDED: [&str; 1] = ["7.038531e-26"];
const F32S: [&str; 4] = ["-0", "0.1", "16777217", "3.4028235e38"];
const F64S: [&str; 4] = ["-0", "0.1", "1e-300", "1.7976931348623157e308"];

fn case_6_floats(seeded: Option<fn(&str) -> Verdict>) -> Result<(), String> {
    let check = |text: &str| match seeded {
        Some(f) => f(text),
        None => one(&probe(), "f.scene", text),
    };
    for (a, b) in DOUBLE_ROUNDED.iter().chain(&F32S).zip(F64S.iter().cycle()) {
        let text = format!(
            "scene s\n  entity a\n    Numbers {{ a: {a}, b: {b}, c: -128, d: [0, 65535] }}\n"
        );
        let v = check(&text);
        if !v.diagnostics.is_empty() {
            return Err(v.report());
        }
        let numbers = Numbers {
            a: a.parse().expect("an f32"),
            b: b.parse().expect("an f64"),
            c: -128,
            d: [0, 65535],
        };
        if component(&v, "s", "a").bytes != encode(&numbers) {
            return Err(format!("{a} or {b} moved"));
        }
    }
    Ok(())
}

#[test]
fn case_6_floats_keep_their_bits() {
    case_6_floats(None).unwrap();
    let neg = one(
        &probe(),
        "f.scene",
        "scene s\n  entity a\n    Numbers { a: -0, b: -0, c: 0, d: [0, 0] }\n",
    );
    assert_eq!(
        component(&neg, "s", "a").bytes[..4],
        (-0.0f32).to_bits().to_le_bytes()
    );
    for (a, id) in [
        ("1e39", "K-float"),
        ("0x1p3", "K-float"),
        ("nan", "K-float"),
        ("5s", "K-unit"),
    ] {
        let text =
            format!("scene s\n  entity a\n    Numbers {{ a: {a}, b: 0, c: 0, d: [0, 0] }}\n");
        let v = one(&probe(), "f.scene", &text);
        assert_eq!(
            v.diagnostics.iter().map(|d| d.fault.id).collect::<Vec<_>>(),
            [id],
            "{a}"
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_6_f32_through_f64_is_refused() {
    fn through(text: &str) -> Verdict {
        check_seeded(
            &probe(),
            &[("f.scene".into(), text.into())],
            Seed::F32ThroughF64,
        )
    }
    let refused = case_6_floats(Some(through)).unwrap_err();
    assert!(refused.starts_with("7.038531e-26 "), "{refused}");
}

mod v0 {
    use exact_game_core::data::Str;
    use exact_game_core::Data;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "t")]
    pub struct T {
        pub a: Str<4>,
        pub n: u16,
    }
}

mod renamed {
    use exact_game_core::data::Str;
    use exact_game_core::Data;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "t")]
    pub struct T {
        pub b: Str<4>,
        pub n: u16,
    }
}

mod with_unit {
    use exact_game_core::data::Str;
    use exact_game_core::Data;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "t")]
    pub struct T {
        pub a: Str<4>,
        #[data(unit = "ticks")]
        pub n: u16,
    }
}

mod wider {
    use exact_game_core::data::Str;
    use exact_game_core::Data;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "t")]
    pub struct T {
        pub a: Str<5>,
        pub n: u16,
    }
}

struct Bare;
impl exact_game_core::Game for Bare {
    type Args = ();
    fn registration() -> exact_game_core::Registration {
        exact_game_core::Registration::new()
    }
    fn setup(_: &mut exact_game_core::World, _: &()) {}
    fn tick(_: &mut exact_game_core::World, _: &exact_game_core::Input, _: &()) {}
}

fn described<T: exact_game_core::authoring::TableRow>() -> Description {
    describe::<Bare, Rows<T>>().expect("one row type")
}

fn wire<T: Data>() -> Vec<u8> {
    let mut w = exact_game_core::data::Writer::new();
    T::shape().encode(&mut w);
    w.into_bytes()
}

/// Case 7: the description's digest moves for a rename under its tag, a unit and
/// a capacity, and the wire schema does not.
fn case_7(digest: fn(&Description) -> u64) -> Result<(), &'static str> {
    let base = digest(&described::<v0::T>());
    let changed = [
        (
            "a rename",
            digest(&described::<renamed::T>()),
            wire::<renamed::T>(),
        ),
        (
            "a unit",
            digest(&described::<with_unit::T>()),
            wire::<with_unit::T>(),
        ),
        (
            "a capacity",
            digest(&described::<wider::T>()),
            wire::<wider::T>(),
        ),
    ];
    for (what, d, w) in changed {
        assert_eq!(w, wire::<v0::T>(), "{what} changes no wire schema");
        if d == base {
            return Err(what);
        }
    }
    Ok(())
}

#[test]
fn case_7_digest_moves_and_wire_does_not() {
    case_7(Description::digest).unwrap();
    assert_eq!(Seq::<Str<2>, 1>::shape(), Seq::<Str<3>, 9>::shape());
}

#[cfg(debug_assertions)]
#[test]
fn seeded_7_digest_without_names_is_refused() {
    assert_eq!(case_7(Description::digest_without_names), Err("a rename"));
}

fn hash(bytes: &[u8]) -> u64 {
    let mut h = Hasher::new();
    h.bytes(bytes);
    h.finish()
}

/// Case 7: the saved world and column schema retain their pins; the input shape
/// includes the content variant (LLP 1183.004 K20).
#[test]
fn case_7_save_and_schema_pins_hold_with_the_content_variant() {
    use exact_game_lantern_field::{Args, LanternField};
    let mut sim = Sim::new::<LanternField>(Args::default(), 7348957, Identity::default()).unwrap();
    let header = exact_game_replay::Recorder::start(&sim, 60)
        .unwrap()
        .finish()
        .unwrap()
        .header()
        .clone();
    sim.step(600);
    let save = sim.save();
    assert_eq!((hash(&save), save.len()), (0xeefc_2e70_8c48_295d, 19166));
    assert_eq!(hash(&header.schema), 0x9f49_81e6_45bc_be94);
    assert_eq!(hash(&header.input_shapes), 0x02c8_c29e_58f5_b92d);
}

#[test]
fn the_description_names_writers_short_names_and_module_paths() {
    let d = lantern_field().description;
    let column = |short: &str| d.columns.iter().find(|c| c.short == short).expect(short);
    use exact_game_core::authoring::Sort;
    let sorts = ["Links", "Derived", "Transform", "WorldPose"].map(|c| column(c).sort);
    assert_eq!(
        sorts,
        [
            Sort::SavedByEngine,
            Sort::SavedByEngine,
            Sort::Saved,
            Sort::DerivedByEngine
        ]
    );
    let collider = column("Collider");
    assert_eq!(collider.name, "exact.collide.collider");
    assert_eq!(d.lists[collider.list as usize].path, "exact_game_collide");
    assert_eq!(d.hz, 60);
    let _ = Vec2::ZERO;
}

exact_game_core::authored! { TableRows { params: [], tables: [v0::T, renamed::T, with_unit::T, wider::T], looks: [] } }
