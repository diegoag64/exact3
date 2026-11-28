//! A file-picture producer with its waiting policy fixed by the build.
#![allow(unexpected_cfgs)]
use exact_game_asset::{
    catalogue, record, Arrival, Cells, Entry, Kind, Place, Sampling, Shelf, Texture, START,
};
use exact_game_core::{math::Pose, *};
use exact_game_render_core::Renderer;
use exact_game_tiles::{Cell, Layer, TileLayer, Tiles};
struct Stage;
impl Game for Stage {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(exact_game_tiles::list())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            let mut layer = Layer::default();
            layer.set([0, 0], Cell { tile: 1, flags: 0 });
            out.instance("picture").look(TileLayer::new(&layer));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(4.0)));
    }
}
#[no_mangle]
pub extern "C" fn picture_arrived() -> u32 {
    let bytes = record::write_picture(
        [2, 2],
        Sampling::Nearest,
        0,
        record::Cut::Grid { cols: 1, rows: 1 },
        &[40, 180, 60, 255].repeat(4),
    );
    let mut hash = data::Hasher::new();
    hash.bytes(&bytes);
    let digest = hash.finish();
    let entry = Entry {
        handle: 10,
        digest,
        group: START,
        bytes: bytes.len() as u32,
        kind: Kind::Picture,
        place: Place::Own,
        sampling: Sampling::Nearest,
        border: 0,
        layer: u32::MAX,
        origin: [0, 0],
        size: [2, 2],
        cells: Cells::Grid([1, 1]),
        keepers: 1,
    };
    let shelf = Shelf::default();
    let mut arrival =
        Arrival::begin(&shelf, catalogue::write(2, [0, 0], &[entry], &[]), 4096).unwrap();
    let mut renderer = Renderer::new(Default::default(), 1, 1);
    renderer.add(Tiles::of_with::<{ cfg!(exact_picture_wait) }>(
        &shelf,
        Texture(10),
    ));
    let mut sim = Sim::new::<Stage>((), 1, Identity::default()).unwrap();
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 32.0,
            height: 32.0,
        },
        1.0,
    );
    sim.present(&Settings::default());
    sim.view(&mut view, &Settings::default());
    if cfg!(exact_picture_wait) {
        renderer.sync(&sim, &[&view]);
    }
    arrival.record(digest, bytes).unwrap();
    arrival
        .step(&mut |target, rect, bytes| {
            exact_game_2d::write_rows(&mut renderer, target, rect, bytes)
        })
        .unwrap();
    renderer.sync(&sim, &[&view]);
    let report = renderer.report(&sim, &view, 1.0);
    assert_eq!(report.seen[0].placed.tint, [40, 180, 60, 255]);
    report.seen.len() as u32
}
