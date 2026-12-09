//! Host-negotiated GPU capabilities thread through `set_capabilities` into
//! `WebGame::renderer`, `Renderer::for_post` overrides, and `Session::make`
//! (LLP 1232.001 D3).
use exact_game_core::{data, Game, Identity, Input, Registration, World};
use exact_game_session::{Origin, Session as CoreSession};
use exact_game_web::{Capabilities, Renderer, Session, WebGame};
use std::cell::Cell;

thread_local! {
    static OBSERVED: Cell<Capabilities> = const { Cell::new(Capabilities(0)) };
}

pub struct DefaultRenderer;
impl Game for DefaultRenderer {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &u32) {}
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}
impl WebGame for DefaultRenderer {
    fn producers(renderer: &mut Renderer) {
        OBSERVED.with(|cell| cell.set(renderer.capabilities()));
    }
    fn identity() -> Identity {
        Identity {
            logic: 0x1230_0001_0001,
            content: 0,
        }
    }
}

pub struct OverriddenRenderer;
impl Game for OverriddenRenderer {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &u32) {}
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}
impl WebGame for OverriddenRenderer {
    fn renderer(capabilities: Capabilities, generation: u32, lifetime: u64) -> Renderer {
        Renderer::for_post(capabilities, generation, lifetime)
    }
    fn producers(renderer: &mut Renderer) {
        OBSERVED.with(|cell| cell.set(renderer.capabilities()));
    }
    fn identity() -> Identity {
        Identity {
            logic: 0x1230_0001_0002,
            content: 0,
        }
    }
}
exact_game_web::export!(OverriddenRenderer);

fn args_and_seed() -> Vec<u8> {
    let mut bytes = data::encode(&0u32);
    bytes.extend(1u64.to_le_bytes());
    bytes
}

fn check_exported_threading(seed_drop_capabilities: bool) -> Result<(), String> {
    let want = Capabilities::TEXTURE_COMPRESSION_ASTC
        | Capabilities::TEXTURE_COMPRESSION_BC
        | Capabilities::TIMESTAMP_QUERIES;
    OBSERVED.with(|cell| cell.set(Capabilities(0)));
    let s = unsafe { &mut *session_new(1, 0) };
    if !seed_drop_capabilities {
        set_capabilities(s, want.0);
    }
    s.bytes = args_and_seed();
    assert_eq!(make(s), 0, "{}", s.message);
    let got = OBSERVED.with(Cell::get);
    unsafe { session_free(s) };
    if got != want {
        return Err(format!("expected {want:?}, got {got:?}"));
    }
    Ok(())
}

#[test]
fn set_capabilities_threads_into_default_overridden_and_core_sessions() {
    let want = Capabilities::TEXTURE_COMPRESSION_BC | Capabilities::TIMESTAMP_QUERIES;

    // Default `WebGame::renderer` receives capabilities set before `make`.
    OBSERVED.with(|cell| cell.set(Capabilities(0)));
    let mut web = Session::new(1, 0);
    web.set_capabilities(want.0);
    web.bytes = args_and_seed();
    assert_eq!(web.make::<DefaultRenderer>(), 0, "{}", web.message);
    assert_eq!(OBSERVED.with(Cell::get), want);

    // Omitting `set_capabilities` preserves `Capabilities::default()` (empty).
    OBSERVED.with(|cell| cell.set(want));
    let mut default_web = Session::new(1, 0);
    default_web.bytes = args_and_seed();
    assert_eq!(
        default_web.make::<DefaultRenderer>(),
        0,
        "{}",
        default_web.message
    );
    assert_eq!(OBSERVED.with(Cell::get), Capabilities::default());

    // Overridden `WebGame::renderer` via the plain `export!` ABI receives the same bits.
    check_exported_threading(false).expect("exported set_capabilities threads into renderer");
    assert!(
        check_exported_threading(true).is_err(),
        "seeded missing set_capabilities must fail the threading check"
    );

    // Core `Session::make` threads `Session::set_capabilities` into `Renderer::new`.
    OBSERVED.with(|cell| cell.set(Capabilities(0)));
    let mut core = CoreSession::new(1, 0);
    core.set_capabilities(want);
    core.make(|| {
        Ok(Origin::of::<DefaultRenderer>(
            DefaultRenderer::identity(),
            data::encode(&0u32),
            1,
            DefaultRenderer::producers,
        ))
    })
    .expect("core session make");
    assert_eq!(OBSERVED.with(Cell::get), want);
}
