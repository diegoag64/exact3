//! A rectangle's handle is data (LLP 1183.006 B2, B3): a component holding one
//! saves and loads, its picture's handle and its name's key. Once its picture's
//! rectangles are renamed and the game baked again, the name is a missing one:
//! the bake refuses a declaration that names it, and a saved component draws
//! its placeholder.

mod support;

use exact_game_2d::{Atlas, Sprite, Sprites};
use exact_game_asset::{assets, Rectangle, Shelf};
use exact_game_asset_bake::Seeds;
use exact_game_core::data::{decode, encode};
use exact_game_core::math::{Pose, Vec2};
use exact_game_core::{
    components, Camera, Data, Game, Identity, Input, Lens, Present, Read, Registration, Settings,
    ViewTick, World,
};
use exact_game_native::{Display, Gpu, Shown, Start, VIEW};
use exact_game_render_core::Renderer;
use std::path::PathBuf;
use support::{pixels, png};

assets! {
    BOARD: Rectangle = "sign.png#board";
}

/// What a component shows: a named rectangle of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Data)]
struct Appearance {
    image: Rectangle,
}

components! { saved: [Appearance], }

struct Signs;

impl Game for Signs {
    type Args = ();
    fn registration() -> Registration {
        let registration = Registration::new()
            .list(list())
            .list(exact_game_2d::list())
            .list(exact_game_render_core::list());
        exact_game_asset::register(registration)
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn((Appearance { image: BOARD },));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Appearance>(w, |_, a, out| {
            out.look(Sprite::of(a.image).size(Vec2::splat(4.0)));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

const SIDE: u32 = 64;

const IDENTITY: Identity = Identity {
    logic: 0x7369_676e,
    content: 0,
};

/// The sign baked with its rectangles named `names`, and none declared: what
/// a game whose declarations name neither sees once the old name is gone.
fn baked(tag: &str, names: [&str; 2], declared: bool) -> Result<PathBuf, Vec<String>> {
    let import = format!(
        "rect \"{}\" 0 0 4 2 pivot 2 2\nrect \"{}\" 0 2 4 2 pivot 2 2\n",
        names[0], names[1]
    );
    let files = [
        ("manifest", b"layer 16\nfilter nearest\n".to_vec()),
        ("sign.png", png(4, 4, &pixels(4, 4))),
        ("sign.png.import", import.into_bytes()),
    ];
    let declared: &[_] = if declared { ASSETS } else { &[] };
    let named = vec![exact_game_asset_bake::Named {
        path: "sign.png".into(),
        kind: exact_game_asset::Kind::Picture,
        file: "content/signs.table".into(),
        line: 1,
    }];
    let done = support::bake::<Signs>(tag, &files, declared, named, Seeds::default());
    done.map(|d| d.0)
}

fn add(renderer: &mut Renderer, shelf: &Shelf) {
    renderer.add(Sprites::new(Atlas::flat(1, 1, &[[255; 4]])).pictures(shelf));
}

#[test]
fn a_rectangles_handle_saves_and_loads_as_its_picture_and_its_key() {
    let a = Appearance { image: BOARD };
    let back: Appearance = decode(&encode(&a)).expect("decoded");
    assert_eq!(back, a);
    let baked = baked("saved", ["board", "post"], true).expect("baked");
    let start = || Start::<Signs>::new(IDENTITY, ()).pictures(&baked, add);
    let mut s = start().session(None).expect("a session");
    let save = s.save().expect("a save");
    let save = s.with_content(&save);
    let mut t = start().session(None).expect("a session");
    t.load(&save).expect("loaded");
    let hash = |s: &mut exact_game_session::Session| s.hash().expect("a hash");
    assert_eq!(hash(&mut s), hash(&mut t));
}

/// What a saved board draws once loaded with the sign baked with `names`:
/// the colours the look report sees, and the picture this machine's adapter
/// draws, where it has one.
fn drawn_after_rename(names: [&str; 2]) -> (Vec<[u8; 4]>, Option<Vec<u8>>) {
    let before = baked("before", ["board", "post"], true).expect("baked");
    let start = Start::<Signs>::new(IDENTITY, ()).pictures(&before, add);
    let mut s = start.session(None).expect("a session");
    let save = s.save().expect("a save");
    let save = s.with_content(&save);
    let after = baked(&format!("after-{}", names[0]), names, false).expect("baked");
    let start = Start::<Signs>::new(IDENTITY, ()).pictures(&after, add);
    let mut s = start.session(None).expect("a session");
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
    let seen = report.seen.iter().filter(|s| s.producer == "sprites");
    (seen.map(|s| s.placed.tint).collect(), picture)
}

#[test]
fn a_saved_rectangle_renamed_since_draws_its_placeholder() {
    let (kept, _) = drawn_after_rename(["board", "post"]);
    let sample: [u8; 4] = pixels(4, 4)[..4].try_into().unwrap();
    assert_eq!(kept, [sample], "the board is drawn");
    let (renamed, picture) = drawn_after_rename(["panel", "post"]);
    match cfg!(debug_assertions) {
        true => assert_eq!(renamed, [[255, 0, 255, 255]], "the placeholder"),
        false => assert_eq!(renamed, Vec::<[u8; 4]>::new(), "nothing"),
    }
    // Four units square about the sprite's pivot, its middle: the rectangle
    // and its pivot are not known.
    if let Some(picture) = picture {
        support::placeholder(&picture, SIDE, [25, 25, 14, 14]).unwrap();
    }
}

#[test]
fn a_declaration_naming_a_renamed_rectangle_is_refused() {
    let refused = baked("declared", ["panel", "post"], true).expect_err("refused");
    let named = refused
        .iter()
        .any(|r| r.contains("A-rect") && r.contains("`board`"));
    assert!(named, "{refused:?}");
}
