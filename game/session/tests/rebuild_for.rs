//! A native host's rebuild for a new target format (`Session::rebuild_for`): what
//! the renderer refuses is refused as a value, and the session is as it was, its
//! generation and pending commands kept, ready for a rebuild the renderer takes.
#![cfg(not(target_arch = "wasm32"))]

use exact_game_core::math::Pose;
use exact_game_core::*;
use exact_game_session::{Seed, Session};
use exact_gpu_device::{Command, Format, PresentTarget};

struct Still;
impl Game for Still {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(4.0)));
    }
}

/// The target view 0 is drawn into, as `[index, generation]`.
fn surface(s: &Session) -> Result<[u32; 2], String> {
    match s.target(ViewId(0)).map_err(String::from)? {
        PresentTarget::Surface { texture, .. } => Ok([texture.index, texture.generation]),
        other => Err(format!("no surface target: {other:?}")),
    }
}

/// The textures pending commands create, as `[index, generation]` and format.
fn created(s: &mut Session) -> Vec<([u32; 2], Format)> {
    let commands = s.made().commands;
    let made = commands.iter().filter_map(|command| match command {
        Command::CreateTexture(h, desc) => Some(([h.index, h.generation], desc.format)),
        _ => None,
    });
    made.collect()
}

/// A session in generation 1 whose game's producers rebuilt its renderer in
/// generation 2 when it was made, with view 0's target queued: the renderer
/// refuses `rebuild_for(2)`, which the session's own generation admits.
fn refused_keeps(seed: Option<Seed>) -> Result<(), String> {
    let mut s = Session::new(1, 1);
    s.seed = seed;
    let args = data::encode(&());
    let origin = || {
        Ok(exact_game_session::Origin::of::<Still>(
            Identity::default(),
            args,
            1,
            |r| r.rebuild(2),
        ))
    };
    s.make(origin).map_err(String::from)?;
    s.attach(ViewId(0), [64.0, 48.0], 1.0)
        .map_err(String::from)?;
    let first = surface(&s)?;
    for _ in 0..2 {
        // Refused twice alike: the first left the session's generation at 1.
        match s.rebuild_for(2, Format::Bgra8Unorm) {
            Err(why) if why.starts_with("E0196") && why.contains("no later than 2") => {}
            Err(why) => return Err(format!("refused as {why}")),
            Ok(()) => return Err("the renderer's refusal was not refused".into()),
        }
        if s.poisoned() {
            return Err("a refused rebuild poisoned the session".into());
        }
    }
    let kept = created(&mut s);
    if kept != [(first, Format::Rgba8Unorm)] || surface(&s)? != first {
        return Err(format!("after a refused rebuild, pending {kept:?}"));
    }
    s.rebuild_for(3, Format::Bgra8Unorm)?;
    let index = first[0];
    match (created(&mut s).as_slice(), surface(&s)?) {
        ([([i, 3], Format::Bgra8Unorm)], [j, 3]) if *i == index && j == index => Ok(()),
        (made, at) => Err(format!(
            "rebuilt in 3, made {made:?} for a target at {at:?}"
        )),
    }
}

#[test]
fn a_rebuild_the_renderer_refuses_leaves_the_session_as_it_was() {
    refused_keeps(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_rebuild_that_commits_first_is_refused() {
    let why = refused_keeps(Some(Seed::RebuildCommitsFirst)).unwrap_err();
    assert!(why.starts_with("refused as E0115"), "{why}");
}
