//! The checks of names (LLP 1183.006 B2, §3 law 10): each refusal with its file,
//! its line and the nearest name, every refusal of a bake at once; and each
//! shown to fail under the seed that breaks it.

mod common;

use common::encode::wav;
use common::game::{declared, picture};
use exact_game_asset::Kind;
use exact_game_asset_bake::{bake, Inputs, Memo, Named, Refusal, Seeds};

/// Two paths whose `fnv1a` hashes are equal: a pair found by a search of
/// distinguished points, with one suffix added to both.
const ONE_ID: [&str; 2] = ["k123e9a837ed6c9ad", "k20f3c45db681bbef"];

fn inputs(
    files: Vec<(&str, Vec<u8>)>,
    declared: Vec<exact_game_core::authoring::Asset>,
    named: Vec<Named>,
) -> Inputs {
    let files = files.into_iter().map(|(p, b)| (p.to_string(), b)).collect();
    Inputs {
        root: "assets".into(),
        files,
        declared,
        named,
        hz: 60,
    }
}

fn refusals(i: &Inputs, seeds: Seeds) -> Vec<Refusal> {
    match bake(i, &Memo::default(), seeds) {
        Ok(_) => Vec::new(),
        Err(r) => r,
    }
}

fn thud() -> Vec<u8> {
    wav(1, 1, 8_000, 16, &[0; 16])
}

/// What a refusal must say: its id, file, line and nearest name.
type Said = (&'static str, &'static str, u32, Option<&'static str>);

/// Each refusal of law 10, and what it must say.
fn cases() -> Vec<(&'static str, Inputs, Said)> {
    let keeper = || ("art/keeper.png", picture(8, 8, 1));
    let scene = |path: &str, kind| Named {
        path: path.into(),
        kind,
        file: "content/camp.scene".into(),
        line: 12,
    };
    let [a, b] = ONE_ID.map(|s| format!("{s}.png"));
    let mut code = declared(&format!("{}.wav", ONE_ID[1]), 2, &[], 9);
    code.code = true;
    vec![
        (
            "missing",
            inputs(
                vec![keeper()],
                vec![declared("art/keepr.png", 1, &[], 3)],
                vec![],
            ),
            ("A-missing", "src/assets.rs", 3, Some("art/keeper.png")),
        ),
        (
            "kind",
            inputs(
                vec![keeper()],
                vec![declared("art/keeper.png", 2, &[], 4)],
                vec![],
            ),
            ("A-kind", "src/assets.rs", 4, None),
        ),
        (
            "a scene's value",
            inputs(
                vec![keeper()],
                vec![],
                vec![scene("art/keper.png", Kind::Picture)],
            ),
            (
                "A-missing",
                "content/camp.scene",
                12,
                Some("art/keeper.png"),
            ),
        ),
        (
            "one id",
            inputs(
                vec![(&a, picture(8, 8, 1)), (&b, picture(8, 8, 2))],
                vec![declared(&a, 1, &[], 5), declared(&b, 1, &[], 6)],
                vec![],
            ),
            ("A-collision", "src/assets.rs", 6, None),
        ),
        (
            "a code sound's id",
            inputs(
                vec![(&format!("{}.wav", ONE_ID[0]), thud())],
                vec![declared(&format!("{}.wav", ONE_ID[0]), 2, &[], 7), code],
                vec![],
            ),
            ("A-collision", "src/assets.rs", 9, None),
        ),
        (
            "a setting",
            inputs(
                vec![keeper(), ("art/keeper.png.import", b"gird 4 2\n".to_vec())],
                vec![declared("art/keeper.png", 1, &[], 3)],
                vec![],
            ),
            ("A-setting", "assets/art/keeper.png.import", 1, Some("grid")),
        ),
        (
            "a fact",
            inputs(
                vec![keeper()],
                vec![declared("art/keeper.png", 1, &["frams"], 8)],
                vec![],
            ),
            ("A-fact", "src/assets.rs", 8, Some("frames")),
        ),
        (
            "a rectangle's name",
            inputs(
                vec![sign(), ("art/sign.png.import", SIGN.to_vec())],
                vec![declared("art/sign.png#bord", 3, &[], 11)],
                vec![],
            ),
            ("A-rect", "src/assets.rs", 11, Some("board")),
        ),
        (
            "a rectangle of a picture cut by a grid",
            inputs(
                vec![sign(), ("art/sign.png.import", b"grid 2 1\n".to_vec())],
                vec![declared("art/sign.png#board", 3, &[], 12)],
                vec![],
            ),
            ("A-rect", "src/assets.rs", 12, None),
        ),
        (
            "a rectangle's picture",
            inputs(
                vec![sign(), ("art/sign.png.import", SIGN.to_vec())],
                vec![declared("art/sigh.png#board", 3, &[], 13)],
                vec![],
            ),
            ("A-missing", "src/assets.rs", 13, Some("art/sign.png")),
        ),
        (
            "a sprite's picture its producer keeps whole",
            inputs(
                vec![
                    ground(),
                    ("art/ground.png.import", b"tiles\ngrid 2 1\n".to_vec()),
                ],
                vec![declared("art/ground.png", 1, &[], 14)],
                vec![],
            ),
            ("A-kind", "src/assets.rs", 14, None),
        ),
        (
            "a scene's picture its producer keeps whole",
            inputs(
                vec![ground(), ("art/ground.png.import", b"glyphs\n".to_vec())],
                vec![declared("art/ground.png", 4, &[], 15)],
                vec![scene("art/ground.png", Kind::Picture)],
            ),
            ("A-kind", "content/camp.scene", 12, None),
        ),
        (
            "a texture not kept whole",
            inputs(
                vec![ground()],
                vec![declared("art/ground.png", 4, &[], 16)],
                vec![],
            ),
            ("A-kind", "src/assets.rs", 16, None),
        ),
        (
            "a scene's rectangle renamed",
            inputs(
                vec![sign(), ("art/sign.png.import", SIGN.to_vec())],
                vec![],
                vec![scene("art/sign.png#bord", Kind::Rectangle)],
            ),
            ("A-rect", "content/camp.scene", 12, Some("board")),
        ),
    ]
}

/// A tile atlas of two cells.
fn ground() -> (&'static str, Vec<u8>) {
    ("art/ground.png", picture(8, 4, 4))
}

/// A sign cut into two named rectangles.
const SIGN: &[u8] = b"rect \"board\" 0 0 8 4 pivot 4 4\nrect \"post\" 3 4 2 4 pivot 1 4\n";

fn sign() -> (&'static str, Vec<u8>) {
    ("art/sign.png", picture(8, 8, 3))
}

#[test]
fn a_rectangle_declared_by_its_name_bakes_and_its_key_finds_it() {
    let i = inputs(
        vec![sign(), ("art/sign.png.import", SIGN.to_vec())],
        vec![
            declared("art/sign.png#board", 3, &[], 11),
            declared("art/sign.png#post", 3, &[], 12),
        ],
        vec![],
    );
    let baked = bake(&i, &Memo::default(), Seeds::default()).expect("baked");
    let c = exact_game_asset::Catalogue::read(&baked.catalogue).expect("a catalogue");
    let post = exact_game_asset::Rectangle::named("art/sign.png#post");
    let e = c.find(post.picture.0).expect("the sign is baked");
    let r = c
        .frame(&e, post.frame())
        .expect("the post is found by its key");
    assert_eq!((r.w, r.h, r.pivot), (2, 4, [1, 4]), "{r:?}");
}

/// A texture declared for a picture its producer keeps whole bakes, as a
/// picture's row, kept as its producer's own.
#[test]
fn a_texture_declared_for_a_picture_kept_whole_bakes() {
    let i = inputs(
        vec![
            ground(),
            ("art/ground.png.import", b"tiles\ngrid 2 1\n".to_vec()),
        ],
        vec![declared("art/ground.png", 4, &[], 14)],
        vec![],
    );
    let baked = bake(&i, &Memo::default(), Seeds::default()).expect("baked");
    let c = exact_game_asset::Catalogue::read(&baked.catalogue).expect("a catalogue");
    let ground = exact_game_asset::Texture::named("art/ground.png");
    let e = c.find(ground.0).expect("the ground is baked");
    assert_eq!(
        (e.kind, e.place),
        (Kind::Picture, exact_game_asset::Place::Own)
    );
}

#[test]
fn each_name_refusal_has_its_file_line_and_nearest_name() {
    for (name, i, (id, file, line, nearest)) in cases() {
        let r = refusals(&i, Seeds::default());
        assert_eq!(r.len(), 1, "{name}: {r:?}");
        let got = (
            r[0].fault.id,
            r[0].file.as_str(),
            r[0].line,
            r[0].fault.nearest.as_deref(),
        );
        assert_eq!(got, (id, file, line, nearest), "{name}: {}", r[0]);
    }
}

#[test]
fn a_bake_gives_every_refusal_at_once_and_reports_a_file_nothing_names() {
    let mut all = inputs(
        vec![
            ("art/keeper.png", picture(8, 8, 1)),
            ("art/spare.png", picture(8, 8, 2)),
        ],
        vec![],
        vec![],
    );
    all.declared = vec![
        declared("art/keepr.png", 1, &[], 3),
        declared("art/keeper.png", 2, &[], 4),
        declared("art/keeper.png", 1, &["frams"], 8),
    ];
    assert_eq!(refusals(&all, Seeds::default()).len(), 3);
    all.declared = vec![declared("art/keeper.png", 1, &[], 3)];
    let baked = bake(&all, &Memo::default(), Seeds::default()).expect("baked");
    assert_eq!(
        baked.notes,
        ["assets/art/spare.png: nothing names this file; it is not written"]
    );
    assert_eq!(baked.records.len(), 1);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_each_name_check_broken_is_refused() {
    use exact_game_asset_bake::Seed;
    let seeds = [
        Seed::MissingUnchecked,
        Seed::KindUnchecked,
        Seed::MissingUnchecked,
        Seed::IdsUnchecked,
        Seed::CodeSoundsIgnored,
        Seed::NearestNone,
        Seed::NearestNone,
        Seed::RectUnchecked,
        Seed::RectUnchecked,
        Seed::MissingUnchecked,
        Seed::WholeUnchecked,
        Seed::WholeUnchecked,
        Seed::WholeUnchecked,
        Seed::RectUnchecked,
    ];
    for ((name, i, (id, file, line, nearest)), seed) in cases().into_iter().zip(seeds) {
        let r = std::panic::catch_unwind(|| refusals(&i, Seeds::seeded(seed))).unwrap_or_default();
        let got = r.first().map(|r| {
            (
                r.fault.id,
                r.file.as_str(),
                r.line,
                r.fault.nearest.as_deref(),
            )
        });
        assert_ne!(
            got,
            Some((id, file, line, nearest)),
            "{name} still refused under {seed:?}"
        );
    }
}
