//! A probe game for spawning (LLP 1183.004 §8 lanes 3 and 4): a prefab whose
//! parameter record holds a bounded string, an optional entity, an option of
//! an option and an enum with payloads, with a keyed child that refers to its
//! root; a prefab whose parameter decodes only above zero; a scene that holds
//! the first prefab; and a table. Its setup spawns the scene; its tick spawns
//! a prefab at tick 3, for a capsule that spawns.

#![allow(dead_code)]

use exact_game_core::authoring::{self, describe, Listing};
use exact_game_core::data::{self, encode, DecodeError, Reader, Shape, Str, Writer};
use exact_game_core::{
    components, Component, Content, Data, Entity, Game, Identity, Input, Registration,
};
use exact_game_core::{Sim, World};
use exact_game_scene::{resolve, Bundle, PrefabId, SceneId, SceneWorld, Scenes};
use exact_game_scene_text::{bake, check, Desc};

/// A count that refuses zero, whose shape is a `u32`'s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Positive(pub u32);

impl Default for Positive {
    fn default() -> Positive {
        Positive(1)
    }
}

impl Data for Positive {
    fn encode(&self, w: &mut Writer) {
        w.u32(self.0);
    }
    fn decode(r: &mut Reader) -> Result<Self, DecodeError> {
        let at = r.position();
        match r.u32()? {
            0 => Err(DecodeError::Invalid {
                at,
                what: "a count above zero",
            }),
            n => Ok(Positive(n)),
        }
    }
    fn shape() -> Shape {
        Shape::U32
    }
}

impl data::SavedField for Positive {
    const INLINE: bool = true;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
#[data(name = "spawn.Mode")]
pub enum Mode {
    #[default]
    Off,
    Dim(u8),
    Lit {
        level: u8,
        hue: u16,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
#[data(name = "spawn.Label")]
pub struct Label {
    pub name: Str<8>,
    pub target: Option<Entity>,
    pub deep: Option<Option<Entity>>,
    pub mode: Mode,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
#[data(name = "spawn.Glow")]
pub struct Glow {
    pub level: u8,
    pub source: Entity,
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
#[data(name = "spawn.Count")]
pub struct Count {
    pub n: Positive,
}

/// The parameters of `rich`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
#[data(name = "spawn.Rich")]
pub struct Rich {
    pub name: Str<8>,
    pub at: Option<Entity>,
    pub deep: Option<Option<Entity>>,
    pub mode: Mode,
}

/// The parameters of `counted`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
#[data(name = "spawn.Counted")]
pub struct Counted {
    pub n: Positive,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
#[data(name = "spawn.Row")]
pub struct Row {
    pub level: u8,
}

components! { saved: [Label, Glow, Count], }

pub struct Authored;
impl authoring::Authored for Authored {
    fn list(to: &mut impl Listing) {
        to.params(Rich::default);
        to.params(Counted::default);
        to.rows::<Row>();
    }
}

pub const RICH: PrefabId = PrefabId::named("rich");
pub const COUNTED: PrefabId = PrefabId::named("counted");
pub const ROOM: SceneId = SceneId::named("room");

/// The probe game: its setup spawns `room` where the bundle has it; its tick spawns `counted` at tick 3.
/// `SEED` names a resolve seed (13: a table's keys scanned).
pub struct G<const SEED: u8 = 0>;
impl<const SEED: u8> Game for G<SEED> {
    type Args = ();
    fn registration() -> Registration {
        let resolve = match SEED {
            #[cfg(debug_assertions)]
            13 => exact_game_scene::resolve_seeded::<Authored, 13>,
            _ => resolve::<Authored>,
        };
        exact_game_scene::register(Registration::new().list(list())).supplied::<Scenes>(resolve)
    }
    fn setup(w: &mut World, _: &()) {
        if w.resource::<Scenes>().part(ROOM.0).is_some() {
            w.spawn_scene(ROOM).expect("the room spawns");
        }
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        if w.tick().0 == 3 {
            let n = Counted { n: Positive(7) };
            w.spawn_prefab(COUNTED, Some("late"), &n).expect("spawns");
        }
    }
}

pub const TEXT: &str = "
prefab rich(Rich)
  entity
    Label { name: $name, target: $at, deep: $deep, mode: $mode }
    Transform { translation: (1, 2, 3) }
    entity light
      Glow { level: 3, source: @ }
      Transform { translation: (0, 1, 0) }

prefab counted(Counted)
  entity
    Count { n: $n }

scene room
  entity lamp
    Glow { level: 1, source: @lamp }
  use rich rich.1 { name: \"one\", at: some(@lamp), deep: some(none), mode: Dim(4) }

table of Row
  b { level: 2 }
  a { level: 1 }
  c { level: 3 }
";

/// The bundle `text` bakes to against `G`'s description.
pub fn baked(text: &str) -> Bundle {
    let description = describe::<G, Authored>().expect("the probe is described");
    let desc = Desc::read(&description.export()).expect("its description reads");
    let verdict = check(&desc, &[("probe.scene".into(), text.into())]);
    assert_eq!(verdict.report(), "", "the probe content checks");
    bake(&desc, &verdict).expect("a check with no refusal bakes")
}

/// A source holding the probe bundle, and its digest.
pub fn source(text: &str) -> (Content, u64) {
    let source = Content::default();
    let digest = source.add(encode(&baked(text)));
    (source, digest)
}

/// A new history of `G<SEED>` from the probe bundle.
pub fn start<const SEED: u8>(source: &Content, digest: u64) -> Sim {
    let starts = [(Scenes::ID, digest)];
    let sim = Sim::new_with::<G<SEED>>((), 7, Identity::default(), source, &starts);
    sim.expect("the probe starts")
}

pub fn text(s: &str) -> Str<8> {
    Str::new(s).expect("a short name")
}
