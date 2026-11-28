//! A probe game whose description holds every shape the checker's cases need,
//! and Lantern Field's own description.

#![allow(dead_code)]

use exact_game_core::authoring::{describe, Authored, Listing};
use exact_game_core::data::{Seq, Str};
use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;
use exact_game_scene_text::{check, Desc, Seed, Verdict};

/// A tuple struct of one field, a defaulted field, a unit, a colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Timed {
    #[data(unit = "ticks")]
    pub wait: u32,
    #[data(unit = "srgb8")]
    pub tint: [u8; 4],
    #[data(default)]
    pub extra: u8,
}

/// Every nesting a capacity and an option may have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Probe {
    pub target: Option<Option<Entity>>,
    pub tags: Seq<Str<2>, 1>,
    pub maybe: Option<Str<2>>,
    pub choice: Choice,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub enum Choice {
    #[default]
    Off,
    Word {
        text: Str<2>,
    },
    Pair(u8, u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Placed {
    pub pose: Pose,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Named {
    pub label: Str<4>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Numbers {
    pub a: f32,
    pub b: f64,
    pub c: i8,
    pub d: [u16; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Aim {
    pub at: Entity,
}

/// Each form a variant is declared in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub enum Form {
    #[default]
    Bare,
    One(u8),
    Two(u8, i16),
    Named {
        a: u8,
    },
    Empty {},
    Nothing(),
}

/// A record written by position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Pair(pub u8, pub i16);

/// The shapes whose bytes are compared with Rust's beyond the cases'.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Shapes {
    pub form: Form,
    pub small: u8,
    pub large: u64,
    pub low: i8,
    pub wide: i64,
    pub text: Str<4>,
    pub seq: Seq<u16, 3>,
    pub arr: [i16; 3],
    pub pair: Pair,
    pub at: Vec3,
    #[data(unit = "ticks")]
    pub signed: i32,
    #[data(unit = "srgb8")]
    pub rgb: [u8; 3],
    pub spin: Quat,
}

/// Holes deep in a value: in a field of a record in an option in a variant's
/// payload in a fixed array, in a sequence's element, at a tuple struct's place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Holes {
    pub slots: [Slot; 2],
    pub list: Seq<Entity, 2>,
    pub pair: Linked,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub enum Slot {
    #[default]
    Empty,
    Held {
        inner: Option<Aimed>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Aimed {
    pub tint: u8,
    pub at: Entity,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Linked(pub u8, pub Entity);

/// An option `n` deep around a type, written `options!(u8; o o …)`.
macro_rules! options {
    ($t:ty;) => { $t };
    ($t:ty; o $($rest:tt)*) => { $crate::common::options!(Option<$t>; $($rest)*) };
}
pub(crate) use options;

/// A record of an option 31 deep: a value of it nests 32 brackets, the ceiling
/// of a value's nesting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Deep {
    pub v: options!(u8; o o o o o o o o o o o o o o o o o o o o o o o o o o o o o o o),
}

/// A look a scene may not write.
#[derive(Clone, Debug, PartialEq)]
pub struct Glow(pub u8);

components! {
    saved: [Timed, Probe, Placed, Named, Numbers, Aim, Shapes, Holes, Deep],
    looks: [Glow],
}

/// Two lists that share a short name.
pub mod east {
    use exact_game_core::*;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "east.twin")]
    pub struct Twin(pub u8);
    components! { saved: [Twin] }
}

pub mod west {
    use exact_game_core::*;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "west.twin")]
    pub struct Twin(pub u8);
    components! { saved: [Twin] }
}

/// A prefab's parameters: a bounded string, and a place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Label {
    pub name: Str<8>,
    pub at: Vec3,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Spot {
    pub at: Vec3,
    pub target: Option<Option<Entity>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
pub struct Row {
    pub n: u16,
    pub tags: Seq<Str<2>, 1>,
}

pub struct ProbeGame;

impl Game for ProbeGame {
    type Args = ();
    fn registration() -> Registration {
        struct G;
        impl exact_game_spatial::Grid for G {
            const CELL: f32 = 4.0;
            const COARSE: u32 = 64;
        }
        let r = Registration::new()
            .list(list())
            .list(east::list())
            .list(west::list());
        exact_game_collide::register::<G>(r)
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

/// The probe's parameter records and row type.
pub struct Listed;

impl Authored for Listed {
    fn list(to: &mut impl Listing) {
        to.params(Label::default);
        to.params(Spot::default);
        to.rows::<Row>();
    }
}

/// A list of one row type.
pub struct Rows<A>(std::marker::PhantomData<A>);

impl<A: exact_game_core::authoring::TableRow> Authored for Rows<A> {
    fn list(to: &mut impl Listing) {
        to.rows::<A>();
    }
}

/// A list of two row types.
pub struct TwoRows<A, B>(std::marker::PhantomData<(A, B)>);

impl<A: exact_game_core::authoring::TableRow, B: exact_game_core::authoring::TableRow> Authored
    for TwoRows<A, B>
{
    fn list(to: &mut impl Listing) {
        to.rows::<A>();
        to.rows::<B>();
    }
}

/// The probe game's description, as its build exports it.
pub fn probe() -> Desc {
    probe_with::<Listed>()
}

/// The probe game's description with other types listed for tools.
pub fn probe_with<A: Authored>() -> Desc {
    let d = describe::<ProbeGame, A>().expect("the probe's list is eligible");
    Desc::read(&d.export()).expect("the probe's description reads")
}

/// A second row type whose Rust name is `Row`.
pub mod other {
    use exact_game_core::*;
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "other.row")]
    pub struct Row {
        pub k: u8,
    }
}

/// Two row types whose ids are one: their names are the pinned colliding pair.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
#[data(name = "k123e9a837ed6c9ad")]
pub struct RowA {
    pub n: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
#[data(name = "k20f3c45db681bbef")]
pub struct RowB {
    pub n: u8,
}

/// The pair of texts with one `fnv1a` id, found once by a search.
pub const COLLIDING: [&str; 2] = ["k123e9a837ed6c9ad", "k20f3c45db681bbef"];

/// The ids of the refusals in a verdict, in order.
pub fn ids(v: &Verdict) -> Vec<&'static str> {
    v.diagnostics.iter().map(|d| d.fault.id).collect()
}

/// Lantern Field's description, as its build exports it.
pub fn lantern_field() -> Desc {
    use exact_game_lantern_field::{authored::Authored, LanternField};
    let d = describe::<LanternField, Authored>().expect("Lantern Field's list is eligible");
    Desc::read(&d.export()).expect("Lantern Field's description reads")
}

/// How long a check may give no verdict before its test calls it hung: a
/// watchdog, and no bound on its work, which the counted laws bound. Times a
/// test reads are printed, never asserted: a machine other builds share can
/// make a verdict of 0.1 s take over a second. K15's bars are read in
/// `measure.rs`.
pub const HUNG_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

/// Checks one text as a file of that name.
pub fn one(desc: &Desc, name: &str, text: &str) -> Verdict {
    check(desc, &[(name.to_string(), text.to_string())])
}

/// How a check runs: plainly, or with a seed planted.
#[derive(Clone, Copy)]
pub struct By(pub Option<Seed>);

pub const PLAIN: By = By(None);

impl By {
    /// Checks one text as a file of that name.
    pub fn one(self, desc: &Desc, name: &str, text: &str) -> Verdict {
        match self.0 {
            #[cfg(debug_assertions)]
            Some(seed) => {
                let files = [(name.to_string(), text.to_string())];
                exact_game_scene_text::check_seeded(desc, &files, seed)
            }
            _ => one(desc, name, text),
        }
    }
}

/// The check `body` passes plainly, and refuses `seed`.
pub fn refuses(seed: Seed, body: fn(By)) {
    body(PLAIN);
    let seeded = std::panic::catch_unwind(|| body(By(Some(seed))));
    assert!(seeded.is_err(), "{seed:?} is not refused");
}

/// The bytes of the first component of the entity keyed `key` in part `part`.
pub fn component(v: &Verdict, part: &str, key: &str) -> exact_game_scene_text::Checked {
    let part = v.parts.iter().find(|p| p.name == part).expect("the part");
    let e = part
        .entities
        .iter()
        .find(|e| e.key.as_deref() == Some(key))
        .expect("the entity");
    e.components[0].1.clone()
}

exact_game_core::authored! { TableRows { params: [], tables: [Row, RowA, RowB], looks: [] } }
