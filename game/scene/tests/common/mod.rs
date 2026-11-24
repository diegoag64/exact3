//! Probe builds of one game, each a version of its types: a bundle baked under
//! one is resolved under another, as a build after an edit of its code resolves
//! content baked before it.

#![allow(dead_code)]

use exact_game_core::authoring::{describe, Authored};
use exact_game_core::data::{encode, fnv1a, refusal::Fragment, Hasher};
use exact_game_core::{Game, Registration};
use exact_game_scene::{Bundle, Scenes};
use exact_game_scene_text::{bake, check, Desc};

/// The resolve a probe build registers: the plain one, or one seeded.
pub fn resolver<A: Authored, const SEED: u8>(
) -> fn(Scenes, &Registration) -> Result<Scenes, Fragment> {
    macro_rules! seeded {
        ($($n:literal)*) => {
            match SEED {
                0 => exact_game_scene::resolve::<A>,
                $(#[cfg(debug_assertions)]
                $n => exact_game_scene::resolve_seeded::<A, $n>,)*
                // The core's content seeds, under the plain resolve.
                20 | 21 => exact_game_scene::resolve::<A>,
                _ => panic!("no seed {SEED}"),
            }
        };
    }
    seeded!(1 2 3 4 5 6 7 8 9 10 11 12)
}

macro_rules! version {
    ($m:ident { $($def:item)* }) => {
        pub mod $m {
            #![allow(dead_code)]
            use exact_game_core::data::{fnv1a, Seq, Str};
            use exact_game_core::authoring::{self, Listing};
            use exact_game_core::{components, Data, Entity, Game, Input, Registration, World};
            use exact_game_scene::Scenes;
            $($def)*
            components! { saved: [Spot, Tags], }
            pub struct Authored;
            impl authoring::Authored for Authored {
                fn list(to: &mut impl Listing) {
                    to.params(Lit::default);
                    to.rows::<Row>();
                }
            }
            pub struct G<const SEED: u8 = 0>;
            impl<const SEED: u8> Game for G<SEED> {
                type Args = ();
                fn registration() -> Registration {
                    let reg = Registration::new()
                        .list(list())
                        .list(exact_game_scene::list())
                        .supplied::<Scenes>(super::resolver::<Authored, SEED>());
                    #[cfg(debug_assertions)]
                    let reg = match SEED {
                        20 => reg.content_seeded(exact_game_core::ContentFault::DecodeOnAdmit),
                        21 => reg.content_seeded(exact_game_core::ContentFault::ResolveOnRestore),
                        _ => reg,
                    };
                    reg
                }
                /// Requires the table row `a`: a load that ran it would be refused
                /// by a bundle edited to lack it.
                fn setup(w: &mut World, _: &()) {
                    let row = <Row as exact_game_core::data::Named>::NAME;
                    let scenes = w.resource::<Scenes>();
                    let found = scenes.row(fnv1a(row.as_bytes()), fnv1a(b"a")).is_some();
                    assert!(found, "setup requires the table row `a`");
                }
                fn tick(_: &mut World, _: &Input, _: &()) {}
            }
        }
    };
}

version!(a {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Inner")]
    pub struct Inner { pub x: f32, pub y: f32 }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "probe.Spot")]
    pub struct Spot { pub inner: Inner, pub level: u8, pub target: Option<Option<Entity>> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Tags")]
    pub struct Tags { pub xs: Seq<Str<2>, 1> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Lit")]
    pub struct Lit { pub inner: Inner, pub tags: Seq<Str<2>, 1> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Row")]
    pub struct Row { pub xs: Seq<Str<2>, 1> }
});

// A defaulted field added to the nested record and, before every other field,
// to the component.
version!(added {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Inner")]
    pub struct Inner { pub x: f32, pub y: f32, #[data(default)] pub z: f32 }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "probe.Spot")]
    pub struct Spot {
        #[data(default, tag = 3)] pub extra: u16,
        #[data(tag = 0)] pub inner: Inner,
        #[data(tag = 1)] pub level: u8,
        #[data(tag = 2)] pub target: Option<Option<Entity>>,
    }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Tags")]
    pub struct Tags { pub xs: Seq<Str<2>, 1> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Lit")]
    pub struct Lit { pub inner: Inner, pub tags: Seq<Str<2>, 1> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Row")]
    pub struct Row { pub xs: Seq<Str<2>, 1> }
});

// The nested record's two fields reordered, their tags kept.
version!(reordered {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Inner")]
    pub struct Inner { #[data(tag = 1)] pub y: f32, #[data(tag = 0)] pub x: f32 }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "probe.Spot")]
    pub struct Spot { pub inner: Inner, pub level: u8, pub target: Option<Option<Entity>> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Tags")]
    pub struct Tags { pub xs: Seq<Str<2>, 1> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Lit")]
    pub struct Lit { pub inner: Inner, pub tags: Seq<Str<2>, 1> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Row")]
    pub struct Row { pub xs: Seq<Str<2>, 1> }
});

// A field added to the nested record with no default.
version!(undefaulted {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Inner")]
    pub struct Inner { pub x: f32, pub y: f32, pub w: f32 }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "probe.Spot")]
    pub struct Spot { pub inner: Inner, pub level: u8, pub target: Option<Option<Entity>> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Tags")]
    pub struct Tags { pub xs: Seq<Str<2>, 1> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Lit")]
    pub struct Lit { pub inner: Inner, pub tags: Seq<Str<2>, 1> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Row")]
    pub struct Row { pub xs: Seq<Str<2>, 1> }
});

// The component's field `level` removed.
version!(removed {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Inner")]
    pub struct Inner { pub x: f32, pub y: f32 }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "probe.Spot")]
    pub struct Spot { #[data(tag = 0)] pub inner: Inner, #[data(tag = 2)] pub target: Option<Option<Entity>> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Tags")]
    pub struct Tags { pub xs: Seq<Str<2>, 1> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Lit")]
    pub struct Lit { pub inner: Inner, pub tags: Seq<Str<2>, 1> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Row")]
    pub struct Row { pub xs: Seq<Str<2>, 1> }
});

// Every string's capacity shrunk from two to one: the wire schemas are equal.
version!(shrunk {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Inner")]
    pub struct Inner { pub x: f32, pub y: f32 }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "probe.Spot")]
    pub struct Spot { pub inner: Inner, pub level: u8, pub target: Option<Option<Entity>> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Tags")]
    pub struct Tags { pub xs: Seq<Str<1>, 1> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Lit")]
    pub struct Lit { pub inner: Inner, pub tags: Seq<Str<2>, 1> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Row")]
    pub struct Row { pub xs: Seq<Str<1>, 1> }
});

// The row type's field reshaped: only the bundle carries its schema.
version!(reshaped {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Inner")]
    pub struct Inner { pub x: f32, pub y: f32 }
    #[derive(Clone, Copy, Debug, PartialEq, Data)]
    #[data(name = "probe.Spot")]
    pub struct Spot { pub inner: Inner, pub level: u8, pub target: Option<Option<Entity>> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Tags")]
    pub struct Tags { pub xs: Seq<Str<2>, 1> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Lit")]
    pub struct Lit { pub inner: Inner, pub tags: Seq<Str<2>, 1> }
    #[derive(Clone, Copy, Debug, Default, PartialEq, Data)]
    #[data(name = "probe.Row")]
    pub struct Row { pub xs: u8 }
});

/// The bundle `text` bakes to against `G`'s description with `A`'s list.
pub fn baked<G: Game, A: Authored>(text: &str) -> Bundle {
    let description = describe::<G, A>().expect("a probe build is described");
    let desc = Desc::read(&description.export()).expect("a described build reads");
    let verdict = check(&desc, &[("probe.scene".into(), text.into())]);
    assert_eq!(verdict.report(), "", "the probe content checks");
    bake(&desc, &verdict).expect("a check with no refusal bakes")
}

/// The digest a source gives the bundle's bytes: the hash of its encoding.
pub fn digest(bundle: &Bundle) -> u64 {
    let mut h = Hasher::new();
    h.bytes(&encode(bundle));
    h.finish()
}

/// The part of a name's id.
pub fn part(scenes: &Scenes, name: &str) -> usize {
    scenes.part(fnv1a(name.as_bytes())).expect("a baked part")
}

/// A refusal's sentence.
pub fn refused<T>(result: Result<T, Fragment>) -> String {
    match result {
        Ok(_) => panic!("a refused bundle resolved"),
        Err(e) => e.to_string(),
    }
}

/// The probe scene: a prefab whose parameter record holds a nested record and
/// a bounded sequence, a scene of option values and a literal string, and a
/// table row.
pub const PROBE: &str = "
prefab lamp(Lit)
  entity
    Spot { inner: $inner, level: 3, target: some(some(@)) }
    Tags { xs: $tags }

scene s
  entity a
    Spot { inner: { x: 1, y: 2 }, level: 1, target: none }
  entity b
    Spot { inner: { x: 3, y: 4 }, level: 2, target: some(none) }
  entity c
    Spot { inner: { x: 5, y: 6 }, level: 3, target: some(some(@a)) }
  use lamp lamp.1 { inner: { x: 7, y: 8 }, tags: [\"cd\"] }

table of Row
  a { xs: [\"ab\"] }
";
