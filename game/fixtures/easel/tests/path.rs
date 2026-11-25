//! The path of a picture from a file, on the window's host (LLP 1183.006 §6 step
//! 2): the bake's records drawn by handle; law 1 with a host; each refusal of a
//! record by its code, and the game not started; arrival bounded a step and a
//! frame, and a steady frame that writes nothing.

use exact_game_asset_bake::{bake_dir, Seeds};
use exact_game_core::authoring::describe;
use exact_game_easel::{hostile, window, Easel, Keeper, ASSETS};
use exact_game_native::{held, Command, Seed, VIEW};
use exact_game_replay::Recorder;
use exact_gpu_device::Command as Gpu;
use std::path::{Path, PathBuf};

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("easel-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    dir
}

/// Bakes `assets` into `out`, as `scene-check … --assets` does.
fn bake(assets: &Path, out: &Path, seeds: Seeds) {
    let mut d = describe::<Easel, ()>().expect("a description");
    d.declare(ASSETS);
    let baked = bake_dir(assets, out, d.assets, vec![], d.hz, seeds);
    baked.unwrap_or_else(|refused| panic!("{refused:?}"));
}

/// A PNG of `rgba` pixels, its rows unfiltered in stored deflate blocks.
fn png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    use exact_game_asset_bake::{inflate::adler32, png::crc32};
    let raw: Vec<u8> = rgba
        .chunks(w as usize * 4)
        .flat_map(|r| [&[0][..], r].concat())
        .collect();
    let mut z = vec![0x78, 0x01];
    let blocks = raw.chunks(65_535).collect::<Vec<_>>();
    for (i, b) in blocks.iter().enumerate() {
        let n = b.len() as u16;
        z.push(u8::from(i + 1 == blocks.len()));
        z.extend(n.to_le_bytes().into_iter().chain((!n).to_le_bytes()));
        z.extend_from_slice(b);
    }
    z.extend(adler32(&raw).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let header = [&w.to_be_bytes()[..], &h.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
    for (kind, data) in [(&b"IHDR"[..], header), (b"IDAT", z), (b"IEND", vec![])] {
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(kind);
        out.extend(&data);
        out.extend(crc32(&[kind, &data]).to_be_bytes());
    }
    out
}

/// The fixture's assets copied, with the keeper sheet repainted or cut otherwise.
fn assets(tag: &str, repaint: bool, cut: &str) -> PathBuf {
    let (from, dir) = (
        Path::new(env!("CARGO_MANIFEST_DIR")).join("assets"),
        temp(tag),
    );
    std::fs::create_dir_all(dir.join("art")).expect("art/");
    std::fs::copy(from.join("manifest"), dir.join("manifest")).expect("the manifest");
    let pixels: Vec<u8> = (0..64 * 16 * 4)
        .map(|i| [i as u8, 255][(i % 4 == 3) as usize])
        .collect();
    let sheet = match repaint {
        true => png(64, 16, &pixels),
        false => std::fs::read(from.join("art/keeper.png")).expect("the sheet"),
    };
    std::fs::write(dir.join("art/keeper.png"), sheet).expect("the sheet");
    std::fs::write(dir.join("art/keeper.png.import"), cut).expect("its settings");
    dir
}

fn baked(tag: &str, repaint: bool, cut: &str, seeds: Seeds) -> PathBuf {
    let out = temp(&format!("{tag}-out"));
    bake(&assets(tag, repaint, cut), &out, seeds);
    out
}

fn run(baked: PathBuf, ticks: u64, seed: Option<Seed>) -> Result<(u64, Vec<u8>, u32), String> {
    let command = Command {
        held: true,
        ticks,
        seed,
        ..Command::default()
    };
    let (world, drawn) = held::run(&window(baked), &command)?;
    let save = world.sim().save();
    let keeper = world
        .sim()
        .world()
        .query::<&Keeper>()
        .iter()
        .next()
        .map(|(_, k)| *k);
    Ok((drawn.hash, save, keeper.expect("the keeper").frame))
}

#[test]
fn the_keeper_turns_through_the_frames_the_bake_counted() {
    let out = baked("frames", false, "grid 4 1\n", Seeds::default());
    for ticks in [0, 8, 16, 24, 32, 40] {
        let (.., frame) = run(out.clone(), ticks, None).expect("a held run");
        assert_eq!(frame, (ticks / 8 % 4) as u32, "after {ticks} ticks");
    }
}

/// Law 1 with a host: a picture repainted moves no hash and no save; the fact
/// that was asked (its frames) moves both.
#[test]
fn a_repainted_picture_moves_no_hash_and_the_fact_asked_does() {
    let at = |tag, repaint, cut, seeds| run(baked(tag, repaint, cut, seeds), 24, None).unwrap();
    let base = at("base", false, "grid 4 1\n", Seeds::default());
    let repainted = at("repainted", true, "grid 4 1\n", Seeds::default());
    let recut = at("recut", false, "grid 2 1\n", Seeds::default());
    assert_eq!(
        (base.0, &base.1),
        (repainted.0, &repainted.1),
        "hash and save"
    );
    assert_ne!(
        (base.0, base.2),
        (recut.0, recut.2),
        "the frames asked for are simulation content"
    );
}

#[test]
#[cfg(debug_assertions)]
fn seeded_a_pictures_digest_in_the_world_moves_the_hash() {
    use exact_game_asset_bake::Seed as Bake;
    let seeded = |tag, repaint| {
        baked(
            tag,
            repaint,
            "grid 4 1\n",
            Seeds::seeded(Bake::DigestInFacts),
        )
    };
    let (a, b) = (seeded("seeded-a", false), seeded("seeded-b", true));
    assert_ne!(run(a, 24, None).unwrap().0, run(b, 24, None).unwrap().0);
}

/// Each record a window must refuse is refused with its code, naming the
/// record's file in a development build, and the game does not start.
#[test]
fn each_hostile_record_is_refused_with_its_code_and_the_game_does_not_start() {
    let (out, cases) = (
        baked("hostile", false, "grid 4 1\n", Seeds::default()),
        temp("cases"),
    );
    hostile::write(&out, &cases).expect("the cases");
    for (case, code) in hostile::CASES {
        let refused = run(cases.join(case), 8, None).expect_err(case);
        assert!(refused.contains(code), "{case}: {refused}");
        let named = !cfg!(debug_assertions) || refused.contains("assets/art/keeper.png");
        assert!(named, "{case} names its file: {refused}");
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_a_digest_not_checked_starts_the_game_on_another_records_bytes() {
    let (out, cases) = (
        baked("unchecked", false, "grid 4 1\n", Seeds::default()),
        temp("u-cases"),
    );
    hostile::write(&out, &cases).expect("the cases");
    assert!(run(cases.join("digest"), 8, Some(Seed::DigestUnchecked)).is_ok());
}

/// The bytes of the keeper's rows (a row is 256 bytes) a frame writes into its
/// layer; the atlas's own texture is written with rows of 16.
fn written(frame: &exact_gpu_device::Frame) -> u32 {
    let bytes = |c: &Gpu| match c {
        Gpu::WriteTexture(_, _, bytes, 256, _) => bytes.length,
        _ => 0,
    };
    frame.commands.iter().map(bytes).sum()
}

/// Arrival under a bound of a quarter of the picture: each step writes the
/// bound into the producer and its upload the bound to the device, no frame is
/// drawn meanwhile, and the step after the last upload ends arrival. The first
/// frame writes no row of the keeper: the device holds them all. A steady view
/// wants nothing.
#[test]
fn arrival_is_bounded_a_step_and_an_upload_and_the_first_frame_writes_no_row() {
    let out = baked("bounded", false, "grid 4 1\n", Seeds::default());
    let mut session = window(out).start.session(None).expect("a session");
    session.attach(VIEW, [64.0, 64.0], 1.0).expect("a view");
    session.layer_bound(1024).expect("a bound");
    let mut uploads = vec![];
    while !session.arrived() {
        let refused = session.frame(VIEW, 1.0).expect_err("no frame before start");
        assert_eq!(refused.code(), "E0171");
        session.advance(0).expect("a step");
        uploads.push(written(&session.upload().expect("an upload")));
    }
    assert_eq!(
        uploads,
        [1024, 1024, 1024, 1024, 0],
        "an upload writes the bound"
    );
    let mut frames = vec![];
    for _ in 0..4 {
        frames.push(written(&session.frame(VIEW, 1.0).expect("a frame").0));
    }
    assert_eq!(frames, [0; 4], "the device holds the keeper before a frame");
    assert!(
        !session.wants_frame(VIEW).expect("a view"),
        "a steady view wants nothing"
    );
}

/// Steps arrival and submits nothing of its uploads: what a host with no device does.
fn arrive(session: &mut exact_game_session::Session) {
    while !session.arrived() {
        session.advance(0).expect("a step");
        session.upload().expect("an upload");
    }
}

/// A window's save loads after ticks and while `start` arrives, as the page's
/// does: the facts it names are supplied with it, and the hash after is that of
/// a run that never saved.
#[test]
fn a_windows_save_loads_after_ticks_and_while_start_arrives() {
    let out = baked("load", false, "grid 4 1\n", Seeds::default());
    let straight = run(out.clone(), 24, None).expect("a held run").0;
    let mut session = window(out.clone()).start.session(None).expect("a session");
    session.attach(VIEW, [64.0, 64.0], 1.0).expect("a view");
    arrive(&mut session);
    session.advance(10).expect("ticks");
    let save = session.save().expect("a save");
    session.advance(5).expect("ticks");
    let loaded = session.load(&session.with_content(&save));
    loaded.expect("a save loads after ticks");
    session.advance(14).expect("ticks");
    assert_eq!(session.hash().expect("a hash"), straight, "after ticks");
    assert_eq!(held_load(&out, None), Ok(straight), "while start arrives");
}

/// A held run of 10 ticks saved, then one that loads it while `start` arrives
/// and runs 14: its hash.
fn held_load(out: &Path, seed: Option<Seed>) -> Result<u64, String> {
    let saved = out.join("saved");
    let command = Command {
        held: true,
        ticks: 10,
        save: Some(saved.clone()),
        ..Command::default()
    };
    let (mut world, drawn) = held::run(&window(out.into()), &command)?;
    held::write(&command, &mut world, &drawn)?;
    let command = Command {
        held: true,
        ticks: 14,
        load: Some(saved),
        seed,
        ..Command::default()
    };
    Ok(held::run(&window(out.into()), &command)?.1.hash)
}

#[test]
#[cfg(debug_assertions)]
fn seeded_a_save_loaded_without_its_content_is_refused() {
    let out = baked("load-bare", false, "grid 4 1\n", Seeds::default());
    let refused = held_load(&out, Some(Seed::LoadsBare)).expect_err("loaded bare");
    assert!(refused.contains("E0"), "{refused}");
}

/// A capsule of 24 ticks recorded on the window's host: its bytes.
fn capsule(baked: PathBuf) -> Vec<u8> {
    let mut session = window(baked).start.session(None).expect("a session");
    session.attach(VIEW, [64.0, 64.0], 1.0).expect("a view");
    arrive(&mut session);
    let mut recorder = Recorder::start(session.sim().expect("a world"), 8).expect("a recorder");
    for _ in 0..24 {
        session.advance(1).expect("a tick");
        recorder
            .observe(session.sim().expect("a world"))
            .expect("observed");
    }
    recorder.finish().unwrap().encode()
}

/// Law 1's capsule: one recorded across a repainted picture holds the same
/// bytes; the fact asked moves them (and a picture's digest in the world, the
/// bake's seed, does too).
#[test]
fn a_capsule_across_a_repainted_picture_is_the_same_bytes() {
    let base = capsule(baked("cap-base", false, "grid 4 1\n", Seeds::default()));
    let repainted = capsule(baked("cap-repainted", true, "grid 4 1\n", Seeds::default()));
    let recut = capsule(baked("cap-recut", false, "grid 2 1\n", Seeds::default()));
    assert!(base == repainted, "a repainted picture moved the capsule");
    assert!(base != recut, "the frames asked for are in the capsule");
}

#[test]
#[cfg(debug_assertions)]
fn seeded_a_pictures_digest_in_the_world_moves_the_capsule() {
    use exact_game_asset_bake::Seed as Bake;
    let seeded = |tag, repaint| {
        let seeds = Seeds::seeded(Bake::DigestInFacts);
        capsule(baked(tag, repaint, "grid 4 1\n", seeds))
    };
    assert!(seeded("cap-seeded-a", false) != seeded("cap-seeded-b", true));
}

/// Whether the first picture shown after arrival draws the keeper's one record,
/// and whether that record is the placeholder (magenta), by the look report.
fn first_shown(seed: Option<Seed>) -> (bool, bool) {
    let out = baked(
        &format!("first-{seed:?}"),
        false,
        "grid 4 1\n",
        Seeds::default(),
    );
    let mut session = window(out).start.session(seed).expect("a session");
    session.attach(VIEW, [64.0, 64.0], 1.0).expect("a view");
    while !session.arrived() {
        let _ = session.frame(VIEW, 1.0);
        session.advance(0).expect("a step");
        session.upload().expect("an upload");
    }
    session.frame(VIEW, 1.0).expect("a frame");
    let report = session.report(VIEW, 1.0).expect("a report");
    let tints: Vec<_> = report.seen.iter().map(|s| s.placed.tint).collect();
    let magenta = tints.iter().any(|t| t[..3] == [255, 0, 255]);
    (tints.len() == 1 && !magenta, magenta)
}

#[test]
fn the_first_frame_shown_holds_every_picture_of_start() {
    assert_eq!(first_shown(None), (true, false));
}

#[test]
#[cfg(debug_assertions)]
fn seeded_a_frame_shown_before_start_has_arrived_keeps_the_placeholder() {
    assert_eq!(first_shown(Some(Seed::ShowsArriving)), (false, true));
}

/// A device rebuilt once `start` has arrived, under a bound of a quarter of the
/// keeper's sheet: whether the session arrives again, and the bytes of rows each
/// upload writes until it has; no frame is drawn meanwhile.
fn rearrived(seed: Option<Seed>) -> (bool, Vec<u32>) {
    let out = baked(
        &format!("rearrived-{seed:?}"),
        false,
        "grid 4 1\n",
        Seeds::default(),
    );
    let mut session = window(out).start.session(seed).expect("a session");
    session.attach(VIEW, [64.0, 64.0], 1.0).expect("a view");
    session.layer_bound(1024).expect("a bound");
    arrive(&mut session);
    session.frame(VIEW, 1.0).expect("a frame");
    session.rebuild(2).expect("a rebuild");
    let closed = !session.arrived();
    let mut uploads = vec![];
    while !session.arrived() && uploads.len() < 64 {
        let refused = session
            .frame(VIEW, 1.0)
            .expect_err("no frame while it arrives");
        assert_eq!(refused.code(), "E0171");
        session.advance(0).expect("a step");
        uploads.push(written(&session.upload().expect("an upload")));
    }
    (closed, uploads)
}

#[test]
fn a_rebuild_once_start_has_arrived_closes_the_gate_until_the_replay_is_written() {
    let (closed, uploads) = rearrived(None);
    assert!(closed, "the rebuild leaves the gate open");
    // The replay writes the keeper's whole layer, 64 by 64, a bound an upload; the
    // step after the last opens the gate and its upload writes nothing.
    assert_eq!(uploads, [vec![1024; 16], vec![0]].concat());
}

#[test]
#[cfg(debug_assertions)]
fn seeded_a_rebuild_that_leaves_the_gate_open_draws_the_replay_unwritten() {
    assert_eq!(
        rearrived(Some(Seed::RebuildLeavesGateOpen)),
        (false, vec![])
    );
}
