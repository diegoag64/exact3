//! A glyph cell that ends on the right edge of its picture (LLP 1183.006 B4):
//! every corner of its quad is drawn from that picture. Checked at the widest
//! picture allowed and at an ordinary one, as a producer's first glyph picture
//! and as its fourth, against the same glyphs given as bytes, pixel for pixel
//! on this machine's adapter; with the seed that finds the picture from each
//! vertex's own place.

mod support;

use exact_game_2d::{Atlas, Glyph, GlyphSet, GlyphSetId, Sprites, Text};
#[cfg(debug_assertions)]
use exact_game_asset::record::ReadSeed;
use exact_game_asset::{assets, Shelf, Texture};
use exact_game_asset_bake::Seeds;
use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_core::{
    components, Camera, Data, Game, Identity, Input, Lens, Present, Read, Registration, Settings,
    Transform, ViewTick, World,
};
use exact_game_native::Start;
use exact_game_render_core::Renderer;
use std::path::PathBuf;
use support::{adapter, drawn, png};

assets! {
    WIDE: Texture = "wide.png";
    NARROW: Texture = "narrow.png";
    FIRST: Texture = "first.png";
    SECOND: Texture = "second.png";
    THIRD: Texture = "third.png";
}

/// The widest glyph picture a producer keeps, and an ordinary one.
const WIDEST: u32 = 8_192;
const ORDINARY: u32 = 12;
const SIDE: u32 = 64;
/// The set drawn: its `?` is the cell that ends on the picture's right edge.
const EDGE: u16 = 20;

/// A word in the edge's set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
struct Word;

components! { saved: [Word], }

struct Edge;

impl Game for Edge {
    type Args = ();
    fn registration() -> Registration {
        let registration = Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list());
        exact_game_asset::register(registration)
    }
    fn setup(w: &mut World, _: &()) {
        let translation = Vec3::new(-6.0, 0.0, 0.0);
        let at = Transform(Pose {
            translation,
            ..Pose::IDENTITY
        });
        w.spawn((Word, at));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Word>(w, |_, _, out| {
            // A texel a pixel: eight texels of line in two units of four pixels.
            let set = GlyphSetId::new(EDGE);
            out.look(Text::new("EASEL", 2.0, [255; 4]).set(set));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

const IDENTITY: Identity = Identity {
    logic: 0x6564_6765,
    content: 0,
};

/// The edge's set over a picture `w` pixels wide: `E` in its first cell and
/// `?` in a cell that ends on its right edge, each six by eight.
fn edge(w: u32, bytes: bool) -> GlyphSet {
    let glyphs = vec![
        Glyph::new('E', [0, 0, 6, 8], 6.0, Vec2::ZERO),
        Glyph::new('?', [w - 6, 0, 6, 8], 6.0, Vec2::ZERO),
    ];
    let (size, rgba) = match bytes {
        true => ([w, 8], support::pixels(w, 8)),
        false => ([0, 0], vec![]),
    };
    let id = GlyphSetId::new(EDGE);
    GlyphSet::new(id, size, rgba, 8.0, 7.0, '?', glyphs)
}

/// A set over another picture, so the edge's picture is a later one.
fn other(id: u16) -> GlyphSet {
    let glyphs = vec![Glyph::new('?', [0, 0, 6, 8], 6.0, Vec2::ZERO)];
    GlyphSet::new(GlyphSetId::new(id), [0, 0], vec![], 8.0, 7.0, '?', glyphs)
}

fn baked(tag: &str) -> PathBuf {
    let glyphs = || b"glyphs\n".to_vec();
    let picture = |w| png(w, 8, &support::pixels(w, 8));
    let files = [
        ("manifest", b"layer 16\nfilter nearest\n".to_vec()),
        ("wide.png", picture(WIDEST)),
        ("wide.png.import", glyphs()),
        ("narrow.png", picture(ORDINARY)),
        ("narrow.png.import", glyphs()),
        ("first.png", picture(6)),
        ("first.png.import", glyphs()),
        ("second.png", picture(6)),
        ("second.png.import", glyphs()),
        ("third.png", picture(6)),
        ("third.png.import", glyphs()),
    ];
    let done = support::bake::<Edge>(tag, &files, ASSETS, vec![], Seeds::default());
    done.unwrap_or_else(|e| panic!("{e:?}")).0
}

type Add = fn(&mut Renderer, &Shelf);

fn sprites(shelf: &Shelf) -> Sprites {
    Sprites::new(Atlas::flat(1, 1, &[[255; 4]]))
        .pictures(shelf)
        .text()
}

/// The edge's set over the picture `W` pixels wide, after `BEFORE` sets over
/// pictures of their own: with none before, the producer's first picture of
/// two, a set over another after it; with three, its fourth and last.
fn kept<const W: u32, const BEFORE: usize>(renderer: &mut Renderer, shelf: &Shelf) {
    let mut sprites = sprites(shelf);
    let others = [FIRST, SECOND, THIRD];
    for (i, picture) in others.into_iter().take(BEFORE).enumerate() {
        sprites = sprites.glyph_picture(shelf, picture, other(30 + i as u16));
    }
    let picture = if W == WIDEST { WIDE } else { NARROW };
    sprites = sprites.glyph_picture(shelf, picture, edge(W, false));
    if BEFORE == 0 {
        sprites = sprites.glyph_picture(shelf, FIRST, other(30));
    }
    renderer.add(sprites);
}

fn from_bytes<const W: u32>(renderer: &mut Renderer, shelf: &Shelf) {
    renderer.add(sprites(shelf).glyph_set(edge(W, true)));
}

#[cfg(debug_assertions)]
fn seeded<const W: u32, const BEFORE: usize>(renderer: &mut Renderer, shelf: &Shelf) {
    shelf.seed(ReadSeed::GlyphIndexEachVertex);
    kept::<W, BEFORE>(renderer, shelf);
}

/// What `add` draws of the word, and what the same set given as bytes does,
/// over the picture `w` pixels wide.
fn pair(out: &std::path::Path, add: Add, w: u32) -> Option<(Vec<u8>, Vec<u8>)> {
    let from: Add = match w {
        WIDEST => from_bytes::<WIDEST>,
        _ => from_bytes::<ORDINARY>,
    };
    let start = |add| Start::<Edge>::new(IDENTITY, ()).pictures(out, add);
    let bytes = drawn(start(from), SIDE)?.0;
    let kept = drawn(start(add), SIDE)?.0;
    assert!(bytes.iter().any(|b| *b != 0), "nothing drawn");
    Some((kept, bytes))
}

#[test]
fn a_glyph_cell_on_its_pictures_right_edge_draws_from_that_picture() {
    if !adapter("a_glyph_cell_on_its_pictures_right_edge_draws_from_that_picture") {
        return;
    }
    let out = baked("edge");
    let cases: [(&str, Add, u32); 4] = [
        ("the widest, first", kept::<WIDEST, 0>, WIDEST),
        ("the widest, fourth", kept::<WIDEST, 3>, WIDEST),
        ("an ordinary, first", kept::<ORDINARY, 0>, ORDINARY),
        ("an ordinary, fourth", kept::<ORDINARY, 3>, ORDINARY),
    ];
    let mut differ = vec![];
    for (name, add, w) in cases {
        let (kept, bytes) = pair(&out, add, w).expect("drawn");
        if kept != bytes {
            differ.push(name);
        }
    }
    assert_eq!(
        differ,
        Vec::<&str>::new(),
        "drawn otherwise than from bytes"
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_glyph_pictures_index_taken_at_each_vertex_is_refused() {
    if !adapter("seeded_a_glyph_pictures_index_taken_at_each_vertex_is_refused") {
        return;
    }
    let out = baked("edge-seeded");
    let (kept, bytes) = pair(&out, seeded::<WIDEST, 0>, WIDEST).expect("drawn");
    assert_ne!(
        kept, bytes,
        "the seed draws the edge's cell from its picture"
    );
}
