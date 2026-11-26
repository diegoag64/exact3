//! Pictures a producer keeps as its own texture (LLP 1183.006 B4, B9): a tile
//! atlas and a glyph set from files. The order producers are added in does
//! not matter; a picture reaches every place that draws it; a saved tile past
//! a sheet baked again smaller draws the placeholder; a sprite of a kept
//! picture draws the placeholder; a second tile atlas and a second glyph
//! picture are admitted; and the device holds one texture a picture, as the
//! bake's ledger counts it. Each with the seed it refuses. Drawn on this
//! machine's adapter; a check that needs one says it was not run where there
//! is none.

mod support;

use exact_game_2d::{Atlas, Blend, Glyph, GlyphSet, GlyphSetId, Sprite, Sprites, Text};
#[cfg(debug_assertions)]
use exact_game_asset::record::ReadSeed;
use exact_game_asset::{assets, Picture, Shelf, Texture};
use exact_game_asset_bake::Seeds;
use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_core::{
    components, Camera, Data, Game, Identity, Input, Lens, Present, Read, Registration, Settings,
    Transform, ViewTick, World,
};
use exact_game_native::{Display, Gpu, Shown, Start, VIEW};
use exact_game_render_core::Renderer;
use exact_game_tiles::{Cell, Layer, TileLayer, TileLook, Tiles};
use std::path::{Path, PathBuf};
#[cfg(debug_assertions)]
use support::refused;
use support::{adapter, drawn, ledger_gpu, png, sampled};

assets! {
    GROUND: Texture = "ground.png";
    WALLS: Texture = "walls.png";
    LETTERS: Texture = "letters.png";
    MARKS: Texture = "marks.png";
    DOTS: Texture = "dots.png";
    PLAIN: Picture = "plain.png";
}

const SIDE: u32 = 64;
/// Each cell of the ground's atlas, and of the walls', one colour.
const GROUND_CELLS: [[u8; 4]; 4] = [
    [200, 40, 40, 255],
    [40, 200, 40, 255],
    [40, 40, 200, 255],
    [200, 200, 40, 255],
];
const WALL_CELLS: [[u8; 4]; 2] = [[40, 200, 200, 255], [200, 40, 200, 255]];

/// What a run shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
struct Case {
    case: u32,
}

const TWO_SETS: u32 = 1;
const SPRITE_OF_KEPT: u32 = 2;
const TWO_ATLASES: u32 = 3;
const TWO_PICTURES: u32 = 4;
const FOUR_TILES: u32 = 5;
const SHARED: u32 = 6;

/// A tile layer; the walls' are drawn from the second atlas.
#[derive(Clone, Default, PartialEq, Data)]
struct Ground {
    cells: Layer,
    walls: bool,
}

/// A word in a glyph set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
struct Word {
    set: u16,
}

/// A sprite of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
struct Card {
    picture: Picture,
}

/// The walls' layer: a look of its own, as one producer draws a look.
#[derive(Clone, PartialEq)]
struct Walls(TileLayer);

impl TileLook for Walls {
    fn tiles(&self) -> &TileLayer {
        &self.0
    }
}

components! { saved: [Ground, Word, Card], looks: [Walls], }

struct Kept;

fn row(tiles: &[u16]) -> Layer {
    let mut layer = Layer::default();
    for (x, tile) in tiles.iter().enumerate() {
        layer.set(
            [x as i32 - 4, 0],
            Cell {
                tile: *tile,
                flags: 0,
            },
        );
    }
    layer
}

fn at(x: f32, y: f32) -> Transform {
    let translation = Vec3::new(x, y, 0.0);
    Transform(Pose {
        translation,
        ..Pose::IDENTITY
    })
}

impl Game for Kept {
    type Args = Case;
    fn registration() -> Registration {
        let registration = Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_tiles::list())
            .list(exact_game_render_core::list());
        exact_game_asset::register(registration)
    }
    fn setup(w: &mut World, case: &Case) {
        let ground = |tiles: &[u16], walls| Ground {
            cells: row(tiles),
            walls,
        };
        match case.case {
            TWO_SETS => {
                w.spawn((Word { set: 1 }, at(-6.0, 4.0)));
                w.spawn((Word { set: 2 }, at(-6.0, -4.0)));
            }
            SPRITE_OF_KEPT => {
                // A sprite of the tile atlas's picture, by its handle.
                let picture = Picture(GROUND.0);
                w.spawn((Card { picture }, at(-4.0, 0.0)));
                w.spawn((Card { picture: PLAIN }, at(4.0, 0.0)));
            }
            TWO_ATLASES => {
                w.spawn((ground(&[1, 2, 3, 4], false), at(0.0, 4.0)));
                w.spawn((ground(&[1, 2, 1, 2], true), at(0.0, -4.0)));
            }
            TWO_PICTURES => {
                w.spawn((Word { set: 1 }, at(-6.0, 4.0)));
                w.spawn((Word { set: 3 }, at(-6.0, -4.0)));
            }
            FOUR_TILES => drop(w.spawn((ground(&[1, 2, 3, 4], false), at(0.0, 0.0)))),
            SHARED => {
                w.spawn((ground(&[1, 2, 3, 4, 5], false), at(0.0, -4.0)));
                w.spawn((Word { set: 1 }, at(-6.0, 4.0)));
            }
            _ => {}
        }
    }
    fn tick(_: &mut World, _: &Input, _: &Case) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Ground>(w, |_, ground, out| {
            let layer = TileLayer::new(&ground.cells);
            match ground.walls {
                true => drop(out.look(Walls(layer))),
                false => drop(out.look(layer)),
            }
        });
        p.each::<Word>(w, |_, word, out| {
            let set = GlyphSetId::new(word.set);
            // A texel a pixel, so each pixel's centre is a texel's: where text
            // is drawn smaller than its texels, nearest sampling meets texel
            // edges, and two layouts of one picture round them otherwise.
            out.look(Text::new("EASEL", 2.0, [255; 4]).set(set));
        });
        p.each::<Card>(w, |_, card, out| {
            out.look(
                Sprite::of(card.picture)
                    .size(Vec2::splat(4.0))
                    .blend(Blend::Alpha),
            );
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

const IDENTITY: Identity = Identity {
    logic: 0x6b65_7074,
    content: 0,
};

/// A picture of `cells` across, each `side` square and one colour.
fn cells(colours: &[[u8; 4]], side: u32) -> Vec<u8> {
    let w = colours.len() as u32 * side;
    (0..w * side)
        .flat_map(|i| colours[((i % w) / side) as usize])
        .collect()
}

/// The glyph pictures' pixels: each glyph's cell its own colours.
fn letters(w: u32) -> Vec<u8> {
    support::pixels(w, 8)
}

/// Glyph set `id` over a picture `w` pixels wide of six by eight cells, the
/// characters `chars` in order, each advancing `advance`.
fn set(id: u16, chars: &str, advance: f32, line: f32, rgba: Option<Vec<u8>>) -> GlyphSet {
    let glyphs = chars.chars().enumerate();
    let glyphs = glyphs.map(|(i, c)| Glyph::new(c, [i as u32 * 6, 0, 5, 7], advance, Vec2::ZERO));
    let w = chars.len() as u32 * 6;
    let (size, rgba) = match rgba {
        Some(rgba) => ([w, 8], rgba),
        None => ([0, 0], vec![]),
    };
    let id = GlyphSetId::new(id);
    GlyphSet::new(id, size, rgba, line, line - 1.0, '?', glyphs.collect())
}

fn sets(bytes: bool) -> [GlyphSet; 3] {
    let rgba = |w| bytes.then(|| letters(w));
    [
        set(1, "EASL?", 6.0, 8.0, rgba(30)),
        set(2, "EASL?", 7.0, 9.0, rgba(30)),
        set(3, "E?", 6.0, 8.0, rgba(12)),
    ]
}

/// The pictures, baked: the ground's atlas and the walls', both `tiles`; the
/// letters, `glyphs` kept by two producers, and the marks, `glyphs`; a plain
/// picture. `ground` is the
/// ground's cells across.
fn baked(tag: &str, ground: usize) -> PathBuf {
    let files = [
        ("manifest", b"layer 16\nfilter nearest\n".to_vec()),
        (
            "ground.png",
            png(ground as u32 * 4, 4, &cells(&GROUND_CELLS[..ground], 4)),
        ),
        (
            "ground.png.import",
            format!("tiles\ngrid {ground} 1\n").into_bytes(),
        ),
        ("walls.png", png(8, 4, &cells(&WALL_CELLS, 4))),
        ("walls.png.import", b"tiles\ngrid 2 1\n".to_vec()),
        ("letters.png", png(30, 8, &letters(30))),
        (
            "letters.png.import",
            b"glyphs\ngrid 5 1\nkeepers 2\n".to_vec(),
        ),
        ("marks.png", png(12, 8, &letters(12))),
        ("marks.png.import", b"glyphs\ngrid 2 1\n".to_vec()),
        ("dots.png", png(12, 8, &letters(12))),
        ("dots.png.import", b"glyphs\n".to_vec()),
        ("plain.png", png(4, 4, &support::pixels(4, 4))),
    ];
    let done = support::bake::<Kept>(tag, &files, ASSETS, vec![], Seeds::default());
    done.unwrap_or_else(|e| panic!("{e:?}")).0
}

fn start(baked: &Path, case: u32, add: Add) -> Start<Kept> {
    Start::<Kept>::new(IDENTITY, Case { case }).pictures(baked, add)
}

type Add = fn(&mut Renderer, &Shelf);

fn text(shelf: &Shelf) -> Sprites {
    Sprites::new(Atlas::flat(1, 1, &[[255; 4]]))
        .pictures(shelf)
        .text()
}

/// The ground's tiles, then sprites with sets 1 and 2 over the letters.
fn letters_two_sets(renderer: &mut Renderer, shelf: &Shelf) {
    renderer.add(Tiles::of(shelf, GROUND));
    let [one, two, _] = sets(false);
    let sprites = text(shelf).glyph_picture(shelf, LETTERS, one);
    renderer.add(sprites.glyph_picture(shelf, LETTERS, two));
}

fn letters_two_sets_from_bytes(renderer: &mut Renderer, shelf: &Shelf) {
    let atlas = Atlas::new([16, 4], [4, 1], cells(&GROUND_CELLS, 4));
    renderer.add(Tiles::new(atlas));
    let [one, two, _] = sets(true);
    renderer.add(text(shelf).glyph_set(one).glyph_set(two));
}

/// Sets 1 and 3, over the letters and the marks.
fn two_pictures(renderer: &mut Renderer, shelf: &Shelf) {
    let [one, _, three] = sets(false);
    let sprites = text(shelf).glyph_picture(shelf, LETTERS, one);
    renderer.add(sprites.glyph_picture(shelf, MARKS, three));
}

fn two_pictures_from_bytes(renderer: &mut Renderer, shelf: &Shelf) {
    let [one, _, three] = sets(true);
    renderer.add(text(shelf).glyph_set(one).glyph_set(three));
}

fn plain(renderer: &mut Renderer, shelf: &Shelf) {
    renderer.add(text(shelf));
}

/// The ground, and the walls from a second atlas.
fn two_atlases(renderer: &mut Renderer, shelf: &Shelf) {
    renderer.add(Tiles::of(shelf, GROUND));
    renderer.add(Tiles::of(shelf, WALLS).drawing::<Walls>());
    renderer.add(text(shelf));
}

fn ground(renderer: &mut Renderer, shelf: &Shelf) {
    renderer.add(Tiles::of(shelf, GROUND));
    renderer.add(text(shelf));
}

/// The colour drawn at the centre of tile `x` of the row at `y` units up.
fn probe(picture: &[u8], x: i32, y: f32) -> [u8; 4] {
    let per = SIDE as f32 / 16.0;
    let px = (SIDE as f32 / 2.0 + (x as f32 + 0.5) * per) as usize;
    let py = (SIDE as f32 / 2.0 - (y + 0.5) * per) as usize;
    let at = (py * SIDE as usize + px) * 4;
    picture[at..at + 4].try_into().expect("a pixel")
}

// 1. The order of `renderer.add`.

/// Easel's pictures added sprites and text first, then the tiles.
fn easel_reversed(renderer: &mut Renderer, shelf: &Shelf) {
    use exact_game_easel::{lettering, GROUND, LETTERS};
    let sprites = Sprites::new(Atlas::flat(4, 1, &[[255; 4]])).pictures(shelf);
    renderer.add(sprites.text().glyph_picture(shelf, LETTERS, lettering()));
    renderer.add(Tiles::of(shelf, GROUND));
}

#[cfg(debug_assertions)]
fn easel_reversed_seeded(renderer: &mut Renderer, shelf: &Shelf) {
    shelf.seed(ReadSeed::SecondRegistration);
    easel_reversed(renderer, shelf);
}

/// Easel's own pictures, as the bake wrote them, and the bake's report.
fn easel_baked(tag: &str) -> (PathBuf, exact_game_asset_bake::Report) {
    let dir = support::temp(tag);
    let mut d = exact_game_core::authoring::describe::<exact_game_easel::Easel, ()>()
        .expect("a description");
    d.declare(exact_game_easel::ASSETS);
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let done =
        exact_game_asset_bake::bake_dir(&assets, &dir, d.assets, vec![], d.hz, Seeds::default());
    (dir, done.unwrap_or_else(|e| panic!("{e:?}")))
}

fn easel_frames(baked: &Path, add: Add) -> Option<(Vec<u8>, Vec<exact_gpu_device::Frame>)> {
    let args = exact_game_easel::Args::default();
    let start = Start::<exact_game_easel::Easel>::new(exact_game_easel::IDENTITY, args);
    drawn(start.pictures(baked, add), SIDE)
}

fn easel(baked: &Path, add: Add) -> Option<Vec<u8>> {
    easel_frames(baked, add).map(|d| d.0)
}

#[test]
fn the_example_draws_the_same_frame_whichever_producer_is_added_first() {
    if adapter("the_example_draws_the_same_frame_whichever_producer_is_added_first") {
        let (out, _) = easel_baked("order");
        let first = easel(&out, exact_game_easel::pictures);
        assert_eq!(first, easel(&out, easel_reversed));
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_producer_registering_an_array_another_keeps_is_refused() {
    if adapter("seeded_a_producer_registering_an_array_another_keeps_is_refused") {
        let (out, _) = easel_baked("order-seeded");
        let why = refused(|| drop(easel(&out, easel_reversed_seeded)));
        let one_name = why.is_some_and(|w| w.contains("one array a name"));
        assert!(one_name, "the seed is admitted");
    }
}

// 2. A picture reaches every place that draws it.

#[test]
fn two_glyph_sets_over_one_picture_draw_as_from_their_bytes() {
    if adapter("two_glyph_sets_over_one_picture_draw_as_from_their_bytes") {
        let out = baked("two-sets", 4);
        let from = drawn(start(&out, TWO_SETS, letters_two_sets_from_bytes), SIDE);
        let kept = drawn(start(&out, TWO_SETS, letters_two_sets), SIDE);
        assert!(
            from.as_ref().unwrap().0.iter().any(|b| *b != 0),
            "nothing drawn"
        );
        assert_eq!(from.map(|d| d.0), kept.map(|d| d.0));
    }
}

/// The letters kept by two producers: as the tiles' atlas, and as set 1's image.
fn shared(renderer: &mut Renderer, shelf: &Shelf) {
    renderer.add(Tiles::of(shelf, LETTERS));
    let [one, ..] = sets(false);
    renderer.add(text(shelf).glyph_picture(shelf, LETTERS, one));
}

#[cfg(debug_assertions)]
fn shared_first_only(renderer: &mut Renderer, shelf: &Shelf) {
    shelf.seed(ReadSeed::FirstOwnerOnly);
    shared(renderer, shelf);
}

fn shared_from_bytes(renderer: &mut Renderer, shelf: &Shelf) {
    renderer.add(Tiles::new(Atlas::new([30, 8], [5, 1], letters(30))));
    let [one, ..] = sets(true);
    renderer.add(text(shelf).glyph_set(one));
}

/// Whether the letters kept by two producers draw as from their bytes.
fn shared_as_from_bytes(tag: &str, add: Add) -> Option<bool> {
    let out = baked(tag, 4);
    let from = drawn(start(&out, SHARED, shared_from_bytes), SIDE)?.0;
    let kept = drawn(start(&out, SHARED, add), SIDE)?.0;
    Some(from == kept)
}

#[test]
fn a_picture_two_producers_keep_draws_in_both() {
    if adapter("a_picture_two_producers_keep_draws_in_both") {
        assert_eq!(shared_as_from_bytes("shared", shared), Some(true));
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_picture_written_into_its_first_producer_alone_is_refused() {
    if adapter("seeded_a_picture_written_into_its_first_producer_alone_is_refused") {
        let found = shared_as_from_bytes("shared-first", shared_first_only);
        assert_eq!(found, Some(false));
    }
}

// 4. A saved tile past a sheet baked again smaller draws the placeholder.

/// What the look report says the tiles draw, after a save of four tiles
/// over an atlas of four cells is loaded with the atlas baked again with
/// `cells`: each tile's tint, in the report's order; and the picture this
/// machine's adapter draws, where it has one.
fn tiles_after_load(tag: &str, cells: usize, add: Add) -> (Vec<[u8; 4]>, Option<Vec<u8>>) {
    let four = baked(&format!("{tag}-four"), 4);
    let mut s = start(&four, FOUR_TILES, ground)
        .session(None)
        .expect("a session");
    s.attach(VIEW, [SIDE as f32; 2], 1.0).expect("a view");
    let save = s.save().expect("a save");
    let save = s.with_content(&save);
    let again = baked(&format!("{tag}-again-{cells}"), cells);
    let mut s = start(&again, 0, add).session(None).expect("a session");
    s.attach(VIEW, [SIDE as f32; 2], 1.0).expect("a view");
    let mut gpu = Gpu::offscreen([SIDE; 2]).ok();
    let mut show = |frame, last| gpu.as_mut().map(|g| g.show(frame, last).expect("shown"));
    while !s.arrived() {
        s.advance(0).expect("a step");
        show(s.upload().expect("an upload"), false);
    }
    s.load(&save).expect("loaded");
    let shown = show(s.frame(VIEW, 1.0).expect("a frame").0, true);
    let picture = shown.map(|shown| match shown {
        Shown::Done(Some(picture)) => picture,
        other => panic!("no picture: {other:?}"),
    });
    let report = s.report(VIEW, 1.0).expect("a report");
    let tiles = report.seen.iter().filter(|s| s.producer == "tiles");
    (
        tiles.map(|s| s.record.words[0].to_le_bytes()).collect(),
        picture,
    )
}

/// The pixels of tile `x` of the row at the origin.
fn tile(x: i32) -> [u32; 4] {
    let per = SIDE / 16;
    [
        (SIDE as i32 / 2 + x * per as i32) as u32,
        SIDE / 2 - per,
        per,
        per,
    ]
}

#[cfg(debug_assertions)]
fn ground_unchecked(renderer: &mut Renderer, shelf: &Shelf) {
    let mut tiles = Tiles::of(shelf, GROUND);
    tiles.seed_cells_unchecked();
    renderer.add(tiles);
    renderer.add(text(shelf));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_tile_drawn_as_an_unchecked_cell_is_refused() {
    let why = refused(|| drop(tiles_after_load("unchecked", 2, ground_unchecked)));
    assert!(
        why.is_some_and(|w| w.contains("a sprite shows cell")),
        "admitted"
    );
}

/// Whether tiles 3 and 4 of the row, past the sheet baked again with two
/// cells, are drawn as the placeholder on this machine's adapter, and the
/// first two as their cells; none where there is no adapter.
fn placeholders_drawn(tag: &str, add: Add) -> Option<Result<(), String>> {
    let (_, picture) = tiles_after_load(tag, 2, add);
    let picture = picture?;
    for (x, cell) in [(-4, GROUND_CELLS[0]), (-3, GROUND_CELLS[1])] {
        let [px, py, ..] = tile(x);
        let at = (((py + 1) * SIDE + px + 1) * 4) as usize;
        assert_eq!(picture[at..at + 4], cell, "tile {x} draws its cell");
    }
    let marked = [-2, -1].map(|x| support::placeholder(&picture, SIDE, tile(x)));
    Some(marked.into_iter().collect())
}

#[test]
fn a_saved_tile_past_a_sheet_baked_again_smaller_draws_the_placeholder() {
    assert_eq!(tiles_after_load("same", 4, ground).0.len(), 4);
    let (seen, _) = tiles_after_load("smaller", 2, ground);
    let marked = seen.iter().filter(|t| t[..3] == [255, 0, 255]).count();
    match cfg!(debug_assertions) {
        true => assert_eq!((seen.len(), marked), (4, 2), "{seen:?}"),
        false => assert_eq!((seen.len(), marked), (2, 0), "{seen:?}"),
    }
    if let Some(drawn) = placeholders_drawn("smaller-drawn", ground) {
        drawn.unwrap();
    }
}

#[cfg(debug_assertions)]
fn ground_sampled(renderer: &mut Renderer, shelf: &Shelf) {
    shelf.seed(ReadSeed::PlaceholderSampled);
    ground(renderer, shelf);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_placeholder_sampled_through_the_kept_picture_is_refused() {
    if let Some(drawn) = placeholders_drawn("sampled", ground_sampled) {
        let why = drawn.expect_err("the seed draws the placeholder");
        assert!(why.contains("not [255, 0, 255, 255]"), "{why}");
    }
}

// 5. A sprite of a picture a producer keeps draws the placeholder.

fn sprites_seen(baked: &Path, add: Add) -> Vec<[u8; 4]> {
    let mut s = start(baked, SPRITE_OF_KEPT, add)
        .session(None)
        .expect("a session");
    s.attach(VIEW, [SIDE as f32; 2], 1.0).expect("a view");
    while !s.arrived() {
        s.advance(0).expect("a step");
        s.upload().expect("an upload");
    }
    s.frame(VIEW, 1.0).expect("a frame");
    let report = s.report(VIEW, 1.0).expect("a report");
    let seen = report.seen.iter().filter(|s| s.producer == "sprites");
    seen.map(|s| s.record.words[0].to_le_bytes()).collect()
}

#[test]
fn a_sprite_of_a_kept_picture_draws_the_placeholder() {
    let out = baked("sprite-of-kept", 4);
    let seen = sprites_seen(&out, plain);
    let marked = seen.iter().filter(|t| t[..3] == [255, 0, 255]).count();
    match cfg!(debug_assertions) {
        true => assert_eq!((seen.len(), marked), (2, 1), "{seen:?}"),
        false => assert_eq!((seen.len(), marked), (1, 0), "{seen:?}"),
    }
    // The card at four units left, four units square.
    if let Some((picture, _)) = drawn(start(&out, SPRITE_OF_KEPT, plain), SIDE) {
        support::placeholder(&picture, SIDE, [9, 25, 14, 14]).unwrap();
    }
}

#[cfg(debug_assertions)]
fn plain_own_as_array(renderer: &mut Renderer, shelf: &Shelf) {
    shelf.seed(ReadSeed::OwnAsArray);
    plain(renderer, shelf);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_kept_pictures_row_taken_as_an_arrays_is_refused() {
    let out = baked("sprite-of-kept-seeded", 4);
    let why = refused(|| drop(sprites_seen(&out, plain_own_as_array)));
    assert!(why.is_some_and(|w| w.contains("4294967295")), "admitted");
}

// 6. A second tile atlas and a second glyph picture are admitted.

#[test]
fn a_second_tile_atlas_is_admitted_and_drawn() {
    if adapter("a_second_tile_atlas_is_admitted_and_drawn") {
        let out = baked("two-atlases", 4);
        let (picture, _) = drawn(start(&out, TWO_ATLASES, two_atlases), SIDE).expect("drawn");
        let found: Vec<[u8; 4]> = (0..4).map(|x| probe(&picture, x - 4, 4.0)).collect();
        assert_eq!(found, GROUND_CELLS);
        let found: Vec<[u8; 4]> = (0..4).map(|x| probe(&picture, x - 4, -4.0)).collect();
        assert_eq!(
            found,
            [WALL_CELLS[0], WALL_CELLS[1], WALL_CELLS[0], WALL_CELLS[1]]
        );
    }
}

#[test]
fn glyph_sets_over_two_pictures_draw_as_from_their_bytes() {
    if adapter("glyph_sets_over_two_pictures_draw_as_from_their_bytes") {
        let out = baked("two-pictures", 4);
        let from = drawn(start(&out, TWO_PICTURES, two_pictures_from_bytes), SIDE);
        let kept = drawn(start(&out, TWO_PICTURES, two_pictures), SIDE);
        assert_eq!(from.map(|d| d.0), kept.map(|d| d.0));
    }
}

#[test]
fn a_fifth_glyph_picture_in_one_producer_is_refused_with_its_fix() {
    let out = baked("five", 4);
    let five = |renderer: &mut Renderer, shelf: &Shelf| {
        let mut sprites = text(shelf);
        for (i, picture) in [LETTERS, MARKS, DOTS, GROUND, WALLS]
            .into_iter()
            .enumerate()
        {
            let glyph = |c, x| Glyph::new(c, [x, 0, 2, 2], 3.0, Vec2::ZERO);
            let glyphs = vec![glyph('E', 0), glyph('?', 2)];
            let id = GlyphSetId::new(10 + i as u16);
            let set = GlyphSet::new(id, [0, 0], vec![], 4.0, 3.0, '?', glyphs);
            sprites = sprites.glyph_picture(shelf, picture, set);
        }
        renderer.add(sprites);
    };
    let made = start(&out, TWO_SETS, five).session(None);
    let why = made.err();
    let fix = "bake the glyphs of several sets into one picture";
    assert!(why.is_some_and(|w| w.contains(fix)), "admitted");
}

// 8. One texture a picture.

#[test]
fn the_device_holds_one_texture_a_picture_as_the_ledger_counts_it() {
    if adapter("the_device_holds_one_texture_a_picture_as_the_ledger_counts_it") {
        let (dir, report) = easel_baked("ledger");
        let (_, frames) = easel_frames(&dir, exact_game_easel::pictures).expect("drawn");
        // What the game computes: its sprites' atlas, one white cell four
        // pixels square; the tile producer's placeholder atlas, a pixel; and
        // the text kind's built-in characters, 95 of five by seven.
        let computed = 4 * 4 * 4 + 4 + 95 * 5 * 7 * 4;
        assert_eq!(
            sampled(&frames),
            ledger_gpu(&report.baked.ledger) + computed
        );
    }
}
