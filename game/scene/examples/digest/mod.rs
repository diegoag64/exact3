//! Lantern Field's bundle, kept as hexadecimal text, resolved under its build:
//! the bundle's digest and a digest of its resolved form, every row's literal
//! and every hole's offset, which every architecture must agree on.

use exact_game_core::data::{decode, Hasher, Writer};
use exact_game_core::Game;
use exact_game_lantern_field::{authored::Authored, LanternField};
use exact_game_scene::{resolve, Bundle, Scenes};

pub const FIXTURE: &str = include_str!("../../tests/field.bundle.hex");

/// The bundle's digest, its resolved form's, and the bytes the resolve validated.
pub fn digests() -> (u64, u64, u64) {
    let nibble = |c: u8| (c as char).to_digit(16).expect("hexadecimal") as u8;
    let text = FIXTURE.trim().as_bytes();
    let bytes: Vec<u8> = text
        .chunks(2)
        .map(|p| nibble(p[0]) << 4 | nibble(p[1]))
        .collect();
    let mut h = Hasher::new();
    h.bytes(&bytes);
    let bundle = decode::<Bundle>(&bytes).expect("the fixture decodes");
    let scenes = resolve::<Authored>(Scenes::new(bundle), &LanternField::registration())
        .unwrap_or_else(|_| panic!("Lantern Field's bundle resolves under its build"));
    let mut resolved = Hasher::new();
    for (p, part) in scenes.bundle().parts.iter().enumerate() {
        for r in 0..part.rows.len() {
            let mut w = Writer::new();
            scenes.assemble(p, r, &mut w, |source, w| {
                w.u32(u32::MAX);
                w.raw(&encode_source(source));
            });
            resolved.bytes(w.as_bytes());
        }
    }
    #[cfg(debug_assertions)]
    let validated = scenes.work().validated;
    #[cfg(not(debug_assertions))]
    let validated = 0;
    (h.finish(), resolved.finish(), validated)
}

fn encode_source(source: exact_game_scene::Source) -> Vec<u8> {
    exact_game_core::data::encode(&source)
}

/// Lantern Field's bundle with a `Key` row added to its scene's last node, a
/// bundle no bake writes, spawned: the code of the refusal, or `"spawned"`.
/// Every build refuses it with E0715.
pub fn keyed_spawn() -> &'static str {
    use exact_game_core::{Component, Content, Data, Identity, Input, Registration, World};
    use exact_game_scene::{Key, Row, SceneWorld, Schema};
    struct Bare;
    impl exact_game_core::Game for Bare {
        type Args = exact_game_lantern_field::Args;
        fn registration() -> Registration {
            crate::field::registration()
        }
        fn setup(_: &mut World, _: &Self::Args) {}
        fn tick(_: &mut World, _: &Input, _: &Self::Args) {}
    }
    let mut b = decode::<Bundle>(&crate::field::bundle()).expect("the fixture decodes");
    let mut shape = Writer::new();
    Key::shape().encode(&mut shape);
    let at = b.schemas.partition_point(|s| s.id < Key::ID);
    let shape = shape.into_bytes();
    b.schemas.insert(at, Schema { id: Key::ID, shape });
    let rows = b.parts.iter_mut().flat_map(|p| p.rows.iter_mut());
    rows.filter(|r| r.column as usize >= at)
        .for_each(|r| r.column += 1);
    let scene = b.parts.iter_mut().find(|p| !p.prefab).expect("a scene");
    let bytes = exact_game_core::data::encode(&Key(1));
    scene.rows.push(Row {
        column: at as u16,
        bytes,
    });
    scene.nodes.last_mut().expect("a node").count += 1;
    let source = Content::default();
    let digest = source.add(exact_game_core::data::encode(&b));
    let starts = [(Scenes::ID, digest)];
    let sim = exact_game_core::Sim::new_with::<Bare>(
        Default::default(),
        1,
        Identity::default(),
        &source,
        &starts,
    );
    let mut sim = sim.unwrap_or_else(|_| panic!("the bundle resolves"));
    let spawned = sim.edit(|w| w.spawn_scene(crate::field::FIELD));
    spawned.map_or_else(|refused| refused.0.data.code, |_| "spawned")
}
