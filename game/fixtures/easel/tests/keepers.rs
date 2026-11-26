//! A picture two producers keep is two arrays, and the bake's ledger counts
//! both (LLP 1183.006 B4, §8): two tile producers of different looks over one
//! picture of 1,024 pixels square, its settings stating `keepers 2`, make the
//! device hold what the ledger charges. A second keeper its settings do not
//! state is refused with its fix in a development build. Each with the seed it refuses: a ledger that
//! charges the picture once, and a shelf that admits a keeper unstated.

mod support;

#[cfg(debug_assertions)]
use exact_game_asset::record::ReadSeed;
use exact_game_asset::{assets, Shelf, Texture};
#[cfg(debug_assertions)]
use exact_game_asset_bake::Seed;
use exact_game_asset_bake::{Report, Seeds};
use exact_game_core::math::{Pose, Vec3};
use exact_game_core::{
    components, Camera, Data, Game, Identity, Input, Lens, Present, Read, Registration, Settings,
    Transform, ViewTick, World,
};
use exact_game_native::Start;
use exact_game_render_core::Renderer;
use exact_game_tiles::{Cell, Layer, TileLayer, TileLook, Tiles};
use std::path::PathBuf;
use support::{adapter, drawn, ledger_gpu, png, sampled};

assets! {
    BIG: Texture = "big.png";
}

const SIDE: u32 = 1_024;

/// A row of tiles; a wall's is drawn as a look of its own.
#[derive(Clone, Default, PartialEq, Data)]
struct Ground {
    cells: Layer,
    walls: bool,
}

/// The walls' layer: a look of its own, as one producer draws a look.
#[derive(Clone, PartialEq)]
struct Walls(TileLayer);

impl TileLook for Walls {
    fn tiles(&self) -> &TileLayer {
        &self.0
    }
}

components! { saved: [Ground], looks: [Walls], }

struct Keepers;

impl Game for Keepers {
    type Args = ();
    fn registration() -> Registration {
        let registration = Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_tiles::list())
            .list(exact_game_render_core::list());
        exact_game_asset::register(registration)
    }
    fn setup(w: &mut World, _: &()) {
        for (y, walls) in [(2.0, false), (-2.0, true)] {
            let mut cells = Layer::default();
            for x in 0..4 {
                let tile = x as u16 + 1;
                cells.set([x - 2, 0], Cell { tile, flags: 0 });
            }
            let translation = Vec3::new(0.0, y, 0.0);
            let at = Transform(Pose {
                translation,
                ..Pose::IDENTITY
            });
            w.spawn((Ground { cells, walls }, at));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Ground>(w, |_, ground, out| {
            let layer = TileLayer::new(&ground.cells);
            match ground.walls {
                true => drop(out.look(Walls(layer))),
                false => drop(out.look(layer)),
            }
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

const IDENTITY: Identity = Identity {
    logic: 0x6b65_6570,
    content: 0,
};

/// The picture, a grid of four by four cells, baked with `import` beside it.
fn baked(tag: &str, import: &str, seeds: Seeds) -> (PathBuf, Report) {
    let files = [
        ("manifest", b"layer 16\nfilter nearest\n".to_vec()),
        ("big.png", png(SIDE, SIDE, &support::pixels(SIDE, SIDE))),
        ("big.png.import", import.as_bytes().to_vec()),
    ];
    let done = support::bake::<Keepers>(tag, &files, ASSETS, vec![], seeds);
    done.unwrap_or_else(|e| panic!("{e:?}"))
}

const TWO: &str = "tiles\ngrid 4 4\nkeepers 2\n";
#[cfg(debug_assertions)]
const ONE: &str = "tiles\ngrid 4 4\n";

/// The ground's tiles and the walls', each producer keeping the picture.
fn both(renderer: &mut Renderer, shelf: &Shelf) {
    renderer.add(Tiles::of(shelf, BIG));
    renderer.add(Tiles::of(shelf, BIG).drawing::<Walls>());
}

#[cfg(debug_assertions)]
fn both_unchecked(renderer: &mut Renderer, shelf: &Shelf) {
    shelf.seed(ReadSeed::KeepersUnchecked);
    both(renderer, shelf);
}

/// What the device was asked to hold for sampling, and what the ledger
/// charges plus what the game computes: each tile producer's placeholder
/// atlas, a pixel. None where there is no adapter.
fn held(
    out: &std::path::Path,
    report: &Report,
    add: fn(&mut Renderer, &Shelf),
) -> Option<[u64; 2]> {
    let start = Start::<Keepers>::new(IDENTITY, ()).pictures(out, add);
    let (_, frames) = drawn(start, 64)?;
    let computed = 2 * 4;
    Some([
        sampled(&frames),
        ledger_gpu(&report.baked.ledger) + computed,
    ])
}

#[test]
fn two_producers_keeping_one_picture_hold_what_the_ledger_counts() {
    if adapter("two_producers_keeping_one_picture_hold_what_the_ledger_counts") {
        let (out, report) = baked("two", TWO, Seeds::default());
        let [device, ledger] = held(&out, &report, both).expect("drawn");
        assert_eq!(device, ledger);
        assert_eq!(device, 2 * u64::from(SIDE * SIDE) * 4 + 8);
    }
}

#[cfg(debug_assertions)]
#[test]
fn a_keeper_its_settings_do_not_state_is_refused_with_its_fix() {
    let (out, _) = baked("one", ONE, Seeds::default());
    let start = Start::<Keepers>::new(IDENTITY, ()).pictures(&out, both);
    let why = start.session(None).err();
    assert!(
        why.as_ref()
            .is_some_and(|w| w.contains("write `keepers 2`")),
        "admitted: {why:?}"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_ledger_that_charges_a_kept_picture_once_is_refused() {
    if adapter("seeded_a_ledger_that_charges_a_kept_picture_once_is_refused") {
        let seeds = Seeds::seeded(Seed::KeepersOnce);
        let (out, report) = baked("once", TWO, seeds);
        let [device, ledger] = held(&out, &report, both).expect("drawn");
        assert_ne!(
            device, ledger,
            "the seed's ledger counts what the device holds"
        );
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_keeper_admitted_unstated_is_refused() {
    if adapter("seeded_a_keeper_admitted_unstated_is_refused") {
        let (out, report) = baked("unchecked", ONE, Seeds::default());
        let [device, ledger] = held(&out, &report, both_unchecked).expect("drawn");
        assert_ne!(
            device, ledger,
            "the seed's device holds what the ledger counts"
        );
    }
}

#[test]
fn keepers_without_a_whole_picture_or_out_of_range_are_refused() {
    for (import, fix) in [
        ("grid 4 4\nkeepers 2\n", "write `tiles` or `glyphs`"),
        ("tiles\nkeepers 9\n", "from 1 to 8"),
        ("tiles\nkeepers 0\n", "from 1 to 8"),
    ] {
        let files = [
            ("manifest", b"layer 16\nfilter nearest\n".to_vec()),
            ("big.png", png(16, 16, &support::pixels(16, 16))),
            ("big.png.import", import.as_bytes().to_vec()),
        ];
        let done = support::bake::<Keepers>("range", &files, &[], vec![], Seeds::default());
        let Err(why) = done else {
            panic!("{import:?} is admitted");
        };
        assert!(why.iter().any(|w| w.contains(fix)), "{import:?}: {why:?}");
    }
}
