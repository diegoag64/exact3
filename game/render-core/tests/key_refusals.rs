//! A refusal of shader keys changes nothing (LLP 1187 D3): for each refusal a
//! session can meet installing or using a game's table (a selection the table
//! lacks, text with no selection, a stale row, a row keyed for another text, keys
//! installed after a frame), the renderer is as it was, the refusal is a value
//! that names what it refuses, and a corrected retry succeeds.
#![cfg(not(target_arch = "wasm32"))]
use crate::common;

use common::*;
use exact_game_render_core::*;
use exact_gpu_device::{Command, ShaderKey};

use std::panic::{catch_unwind, AssertUnwindSafe};

/// What a frame of the fixture creates its modules from: texts, and keys.
fn made(renderer: &mut Renderer) -> (usize, usize) {
    let mut sim = exact_game_drift::drawn(exact_game_drift::Args::default());
    let mut view = view(64, 64);
    advance(renderer, &mut sim, &mut [&mut view], 1);
    let frame = renderer.frame(&sim, &view, 1.0, target(0, 1));
    let count = |f: fn(&Command) -> bool| frame.commands.iter().filter(|c| f(c)).count();
    (
        count(|c| matches!(c, Command::CreateShaderModule(..))),
        count(|c| matches!(c, Command::CreateBakedShaderModule(..))),
    )
}

/// The fixture's producers on a renderer that records their selections.
fn recording() -> Renderer {
    let mut r = Renderer::new(Default::default(), 1, 1);
    r.record_selections().unwrap();
    r.add(exact_game_drift::sprites());
    r.add(exact_game_drift::meshes());
    r
}

/// The table the fixture's build writes.
fn table() -> ShaderKeys {
    recording().shader_table(text_key).unwrap()
}

fn without(mut keys: ShaderKeys, name: &str) -> ShaderKeys {
    keys.0.retain(|s, _| s.name != name);
    keys
}

/// What a renderer holds that a refusal must leave alone.
fn state(r: &Renderer) -> (Vec<String>, Vec<Option<Selection>>, Vec<Option<ShaderKey>>) {
    let texts = r.shaders().into_iter().map(|s| s.text).collect();
    (texts, r.selections(), r.shader_keys())
}

#[test]
fn a_selection_absent_from_the_table_changes_nothing() {
    let mut failures = Vec::new();
    let mut r = Renderer::new(Default::default(), 1, 1);
    r.record_selections().unwrap();
    r.install_shader_keys(without(table(), "sprites")).unwrap();
    r.add(exact_game_drift::meshes());
    let before = state(&r);
    let added = catch_unwind(AssertUnwindSafe(|| r.try_add(exact_game_drift::sprites())));
    match added {
        Ok(Err(e)) if e.starts_with("sprites [") => (),
        Ok(other) => failures.push(format!("the refusal reads {other:?}")),
        Err(_) => failures.push("the refusal is a panic, not a value".to_string()),
    }
    if state(&r) != before {
        failures.push("the refused producer changed the renderer".into());
    }
    // Corrected: the whole table, then the producer again.
    r.install_shader_keys(table()).unwrap();
    let retried = catch_unwind(AssertUnwindSafe(|| r.try_add(exact_game_drift::sprites())));
    match retried {
        Ok(Ok(())) if made(&mut r) == (0, 2) => (),
        Ok(Ok(())) => failures.push(format!("the retry made {:?}", made(&mut r))),
        Ok(Err(e)) => failures.push(format!("the retry is refused: {e}")),
        Err(e) => failures.push(format!(
            "the retry is refused: {}",
            e.downcast_ref::<String>().cloned().unwrap_or_default()
        )),
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn text_with_no_selection_changes_nothing() {
    let mut r = recording();
    let mut keys = table();
    // Recorded nowhere: the table's rows under another producer's name.
    keys.0 = keys
        .0
        .into_iter()
        .map(|(mut s, row)| {
            s.name += "-other";
            (s, row)
        })
        .collect();
    let before = state(&r);
    let refusal = r.install_shader_keys(keys).unwrap_err();
    assert!(
        refusal.contains("is not in the game's shader bundle"),
        "{refusal}"
    );
    assert_eq!(state(&r), before);
    assert_eq!(made(&mut r), (2, 0), "the renderer still sends its text");
    let mut corrected = recording();
    corrected.install_shader_keys(table()).unwrap();
    assert_eq!(made(&mut corrected), (0, 2));
}

/// A row whose key was swapped for another valid key of the same table, its
/// text's digest left as it was: the key is not the one the text this build
/// assembles has, in every build.
#[test]
fn a_row_keyed_for_another_text_is_refused_in_every_build() {
    let mut keys = table();
    let sprites = keys
        .0
        .iter()
        .find(|(s, _)| s.name == "sprites")
        .unwrap()
        .1
        .key;
    let meshes = keys.0.iter_mut().find(|(s, _)| s.name == "meshes").unwrap();
    meshes.1.key = sprites;
    let mut r = recording();
    let before = state(&r);
    let refusal = r.install_shader_keys(keys);
    assert!(
        refusal.as_ref().is_err_and(|e| e.starts_with("meshes")),
        "{refusal:?}"
    );
    assert_eq!(state(&r), before);
    r.install_shader_keys(table()).unwrap();
    assert_eq!(made(&mut r), (0, 2));
}

#[cfg(debug_assertions)]
#[test]
fn a_stale_row_changes_nothing() {
    let mut keys = table();
    let meshes = keys.0.iter_mut().find(|(s, _)| s.name == "meshes").unwrap();
    *meshes.1 = Row::new(meshes.1.key, "// another text");
    let mut r = recording();
    let before = state(&r);
    let refusal = r.install_shader_keys(keys).unwrap_err();
    assert!(
        refusal.starts_with("meshes was baked from other text"),
        "{refusal}"
    );
    assert_eq!(state(&r), before);
    r.install_shader_keys(table()).unwrap();
    assert_eq!(made(&mut r), (0, 2));
}

#[test]
fn a_late_install_changes_nothing() {
    let mut r = recording();
    assert_eq!(made(&mut r), (2, 0));
    let before = state(&r);
    let refusal = r.install_shader_keys(table()).unwrap_err();
    assert!(refusal.contains("after a frame made a module"), "{refusal}");
    assert_eq!(state(&r), before);
    let mut corrected = recording();
    corrected.install_shader_keys(table()).unwrap();
    assert_eq!(made(&mut corrected), (0, 2));
}

/// A renderer that was never asked to record selections records none, and keys
/// installed in it are refused with the fix; one asked after a producer is refused.
#[test]
fn selections_are_recorded_only_where_a_sink_asks() {
    let mut r = renderer(None);
    assert!(r.selections().iter().all(Option::is_none));
    let before = state(&r);
    let refusal = r.install_shader_keys(table()).unwrap_err();
    assert!(refusal.contains("Renderer::record_selections"), "{refusal}");
    assert_eq!(state(&r), before);
    let refusal = r.record_selections().unwrap_err();
    assert!(refusal.contains("before the first producer"), "{refusal}");
}

/// A producer of a game's own, recording `part` for its text.
struct Own(&'static str, &'static [u32]);
impl Producer for Own {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("own");
        r.shader(format!(
            "@vertex fn v() -> @builtin(position) vec4f {{ return vec4f(0.0); }}\n\
             @fragment fn f() -> @location(0) vec4f {{ return vec4f(1.0); }} // {}",
            self.0
        ));
        r.shader_part(1, self.1);
        r.pipeline(
            Pipeline::new(Role::Color, "v", &[])
                .procedural()
                .fragment("f"),
        );
    }
    fn sync(&mut self, _: &Changes<'_>, _: &mut Records<'_>) {}
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}

/// A table built from registrations is checked as it is inserted: one selection
/// with two texts is refused, naming both registrations; one with one text twice is
/// one row.
#[test]
fn a_table_refuses_one_selection_with_two_keys() {
    let mut r = Renderer::new(Default::default(), 1, 1);
    r.record_selections().unwrap();
    r.add(Own("first", &[1]));
    r.add(Own("second", &[1]));
    let refusal = r.shader_table(text_key).unwrap_err();
    assert!(
        refusal.contains("own [1 1 1] is given two keys, by producer 0 (own) and by producer 1"),
        "{refusal}"
    );
    let mut same = Renderer::new(Default::default(), 1, 1);
    same.record_selections().unwrap();
    same.add(Own("first", &[1]));
    same.add(Own("first", &[1]));
    assert_eq!(same.shader_table(text_key).unwrap().0.len(), 1);
}
