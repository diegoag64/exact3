//! A session whose executor compiles no source names each shader by key (LLP 1187
//! D3): with the game's table installed, every module a frame creates, the pixel
//! clear's too, is created by the key the table gives its selection, and a
//! registration the table lacks, or text no selection was recorded for, is refused
//! by name before any frame. Each `seeded_` test is a failure a check refuses.
#![cfg(not(target_arch = "wasm32"))]
use crate::common;

use common::*;
use exact_game_2d::PixelArt;
use exact_game_core::*;
use exact_game_render_core::*;
use exact_gpu_device::{Command, Frame, ShaderKey};

fn drift() -> Sim {
    exact_game_drift::drawn(exact_game_drift::Args::default())
}

/// The first frame of the fixture's producers, and what it creates its modules by.
fn first_frame(renderer: &mut Renderer) -> (Frame, usize, Vec<ShaderKey>) {
    let (mut sim, mut view) = (drift(), view(64, 64));
    advance(renderer, &mut sim, &mut [&mut view], 1);
    let frame = renderer.frame(&sim, &view, 1.0, target(0, 1));
    let texts = frame
        .commands
        .iter()
        .filter(|c| matches!(c, Command::CreateShaderModule(..)))
        .count();
    let keys = frame
        .commands
        .iter()
        .filter_map(|c| match c {
            Command::CreateBakedShaderModule(_, key, _) => Some(*key),
            _ => None,
        })
        .collect();
    (frame, texts, keys)
}

/// The key of a text, as the bake gives it.
fn key_of(text: &str) -> ShaderKey {
    text_key(text)
}

/// The table a build writes for `renderer`.
fn table(renderer: &Renderer) -> ShaderKeys {
    renderer.shader_table(key_of).unwrap()
}

/// The fixture's producers on a renderer that records their selections.
fn recording(fault: Option<RenderFault>) -> Renderer {
    let mut renderer = Renderer::new(Default::default(), 1, 1);
    renderer.record_selections().unwrap();
    renderer.add(exact_game_drift::sprites());
    renderer.add(exact_game_drift::meshes());
    inject(&mut renderer, fault);
    renderer
}

fn keyed(fault: Option<RenderFault>) -> (usize, Vec<ShaderKey>, ShaderKeys) {
    let mut renderer = recording(None);
    let keys = table(&renderer);
    renderer.install_shader_keys(keys.clone()).unwrap();
    inject(&mut renderer, fault);
    let (_, texts, sent) = first_frame(&mut renderer);
    (texts, sent, keys)
}

#[test]
fn a_keyed_session_creates_each_module_by_its_key() {
    let (texts, sent, keys) = keyed(None);
    let wanted = recording(None)
        .shaders()
        .iter()
        .map(|s| key_of(&s.text))
        .collect::<Vec<_>>();
    assert_eq!((texts, &sent), (0, &wanted), "{keys:?}");
    // Without keys the same producers send their text, and record the same selections.
    let mut plain = recording(None);
    assert_eq!(table(&plain), keys);
    let (_, texts, sent) = first_frame(&mut plain);
    assert_eq!((texts, sent.len()), (2, 0));
}

#[cfg(debug_assertions)]
#[test]
fn seeded_text_for_keys_is_refused() {
    let (texts, sent, _) = keyed(Some(RenderFault::TextForKeys));
    assert!(texts == 2 && sent.is_empty(), "{texts} {sent:?}");
}

#[test]
fn a_registration_outside_the_table_is_refused_by_name() {
    let mut renderer = recording(None);
    let mut keys = table(&renderer);
    let sprites = keys.0.keys().find(|s| s.name == "sprites").unwrap().clone();
    keys.0.remove(&sprites);
    let refusal = renderer.install_shader_keys(keys.clone()).unwrap_err();
    assert!(
        refusal.starts_with("sprites [") && refusal.contains("not in the game's shader bundle"),
        "{refusal}"
    );
    // A producer added after the table is refused as it is added, as a value.
    let mut late = Renderer::new(Default::default(), 1, 1);
    late.record_selections().unwrap();
    late.install_shader_keys(keys).unwrap();
    let message = late.try_add(exact_game_drift::sprites()).unwrap_err();
    assert!(message.starts_with("sprites ["), "{message}");
}

/// A producer whose text has no selection: what a game's own producer that calls
/// `Registrar::shader` alone registers.
struct Own;
impl Producer for Own {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("own");
        r.look::<Place>();
        r.shader(
            "@vertex fn v() -> @builtin(position) vec4f { return vec4f(0.0); }\n\
             @fragment fn f() -> @location(0) vec4f { return vec4f(1.0); }",
        );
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

#[test]
fn text_with_no_selection_is_refused_with_how_to_declare_it() {
    let mut renderer = Renderer::new(Default::default(), 1, 1);
    renderer.record_selections().unwrap();
    renderer.add(Own);
    assert_eq!(renderer.selections(), vec![None]);
    let refusal = renderer
        .install_shader_keys(ShaderKeys::default())
        .unwrap_err();
    assert!(
        refusal.starts_with("own registers shader text with no recorded selection")
            && refusal.contains("Registrar::shader_part"),
        "{refusal}"
    );
}

#[test]
fn the_pixel_clear_is_keyed_and_refused_by_name() {
    // Integer scaling with bars: the view is cleared around its grid.
    let pixel = PixelArt::new([4; 2]).integer_scale([0; 4]);
    let make = || {
        let mut r = Renderer::new(Default::default(), 1, 1);
        r.record_selections().unwrap();
        r.add(exact_game_drift::sprites().pixel_art(pixel.clone()));
        r
    };
    let mut renderer = make();
    let mut keys = table(&renderer);
    renderer.install_shader_keys(keys.clone()).unwrap();
    pixel.attach(&mut renderer, ViewId(0));
    let (_, texts, sent) = first_frame(&mut renderer);
    let clear = keys.0[&Selection {
        name: PIXEL_CLEAR.into(),
        words: Vec::new(),
    }]
        .key;
    assert!(texts == 0 && sent.contains(&clear), "{texts} {sent:?}");
    keys.0.retain(|s, _| s.name != PIXEL_CLEAR);
    let refusal = make().install_shader_keys(keys).unwrap_err();
    assert!(refusal.starts_with("pixel-clear []"), "{refusal}");
}

#[test]
fn keys_are_installed_before_the_first_frame() {
    let mut renderer = recording(None);
    let keys = table(&renderer);
    first_frame(&mut renderer);
    let refusal = renderer.install_shader_keys(keys).unwrap_err();
    assert!(refusal.contains("after a frame made a module"), "{refusal}");
}

#[test]
fn a_table_reads_back_as_written_and_refuses_disorder() {
    let keys = table(&recording(None));
    let mut bytes = keys.encode();
    bytes.extend(b"manifest");
    let (read, rest) = ShaderKeys::decode(&bytes).unwrap();
    assert_eq!((read, rest), (keys.clone(), b"manifest".as_slice()));
    for cut in [4, 13, bytes.len() - 9] {
        assert!(ShaderKeys::decode(&bytes[..cut]).is_err(), "{cut}");
    }
    // Rows out of order: the first row's name made later than the second's.
    let mut swapped = keys.encode();
    let at = swapped.windows(6).position(|w| w == b"meshes").unwrap();
    swapped[at..at + 6].copy_from_slice(b"zzzzzz");
    assert!(ShaderKeys::decode(&swapped).is_err());
}

/// A row baked from other text than this build assembles is refused as stale, in
/// a development build, by the selection's name.
#[cfg(debug_assertions)]
#[test]
fn a_stale_row_is_refused_by_name() {
    let mut renderer = recording(None);
    let mut keys = table(&renderer);
    let meshes = keys.0.iter_mut().find(|(s, _)| s.name == "meshes").unwrap();
    *meshes.1 = Row::new(meshes.1.key, "// another text");
    let refusal = renderer.install_shader_keys(keys).unwrap_err();
    assert!(
        refusal.starts_with("meshes was baked from other text"),
        "{refusal}"
    );
}
