//! Lantern Field's content baked and resolved under its own build: the bundle's
//! digest is the hash of the baked bytes and is pinned, as is the digest of its
//! resolved form, so a wasm build (`examples/scene_digest_wasm.rs`) is compared
//! with this one; the fixture beside this file is the bake, as hexadecimal text.

#[path = "../examples/digest/mod.rs"]
mod digest;
#[path = "../../fixtures/lantern-field/examples/field/mod.rs"]
mod field;

use exact_game_core::authoring::describe;
use exact_game_core::data::encode;
use exact_game_lantern_field::{authored::Authored, LanternField};
use exact_game_scene_text::{bake, check, Desc};

/// The bundle's digest and its resolved form's, on every architecture.
const PINNED: (u64, u64) = (0x78b1_bd51_91fe_cc18, 0x2f56_275f_5773_2455);

/// The hash of the world spawned from the scene, at tick 0 and 600, seed 11.
const SPAWNED: [u64; 2] = [0x1977_ce5c_c512_f6f6, 0x1e59_6a33_4ecd_167a];

fn baked() -> Vec<u8> {
    let description = describe::<LanternField, Authored>().expect("Lantern Field is described");
    let desc = Desc::read(&description.export()).expect("its description reads");
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../fixtures/lantern-field/content"
    );
    let text = std::fs::read_to_string(format!("{dir}/field.scene")).expect("the scene");
    let verdict = check(&desc, &[("field.scene".into(), text)]);
    assert_eq!(verdict.report(), "");
    encode(&bake(&desc, &verdict).expect("a bake"))
}

#[test]
fn lantern_fields_bundle_is_the_fixture_and_its_digests_are_pinned() {
    let bytes = baked();
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        hex,
        digest::FIXTURE.trim(),
        "the fixture is the bake: write it again"
    );
    let (bundle, resolved, work) = digest::digests();
    println!(
        "bundle {bundle:#018x}, resolved {resolved:#018x}, {} bytes",
        bytes.len()
    );
    assert_eq!((bundle, resolved), PINNED);
    let _ = work;
}

#[test]
fn the_world_spawned_from_lantern_fields_scene_has_its_pinned_hash() {
    let (mut sim, _) = field::start::<field::FromScene>(Default::default(), 11);
    let at0 = sim.hash();
    sim.step(600);
    println!("spawned {at0:#018x}, after 600 ticks {:#018x}", sim.hash());
    assert_eq!([at0, sim.hash()], SPAWNED);
}

#[test]
fn a_bundle_that_writes_a_key_is_refused_by_its_spawn() {
    assert_eq!(digest::keyed_spawn(), "E0715");
}
