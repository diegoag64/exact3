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
    ]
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
