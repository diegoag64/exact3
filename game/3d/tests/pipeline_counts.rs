use exact_game_3d::{ModelAssets, Shadows, Solids};
use exact_game_asset::{catalogue, Shelf};
use exact_game_core::*;
use exact_game_render_core::Renderer;
use exact_gpu_device::{Command, PresentTarget};

struct Empty;
impl Game for Empty {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(exact_game_3d::list())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(math::Pose::IDENTITY, Lens::orthographic(4.0)));
    }
}
fn pipelines(mode: u8, shadows: bool) -> usize {
    let assets =
        ModelAssets::new(Shelf::default(), &catalogue::write(256, [0; 2], &[], &[])).unwrap();
    let mut solids = Solids::new();
    if shadows {
        solids.shadows(Shadows::new().size(64).cascades(1).distance(10.0));
    }
    let mut r = Renderer::new(Default::default(), 1, 1);
    if mode != 0 {
        let solids = if mode == 2 {
            solids.socket_models(assets, 1, 1)
        } else {
            solids.animated_models(assets, 1, 1)
        }
        .unwrap()
        .0;
        r.add(solids);
    } else {
        solids.models(assets);
        r.add(solids);
    }
    let mut sim = Sim::new::<Empty>((), 1, Identity::default()).unwrap();
    let mut view = View::new(
        ViewId(0),
        Size {
            width: 16.0,
            height: 16.0,
        },
        1.0,
    );
    r.advance(&mut sim, &mut [&mut view], 0, &Settings::default());
    r.frame(
        &sim,
        &view,
        1.0,
        PresentTarget::SharedTexture(exact_gpu_device::Handle::new(0, 1)),
    )
    .commands
    .iter()
    .filter(|c| matches!(c, Command::CreateRenderPipeline(..)))
    .count()
}
#[test]
fn model_capabilities_register_only_their_pipelines() {
    let counts = [false, true].map(|shadows| [0, 1, 2].map(|mode| pipelines(mode, shadows)));
    println!("pipelines [models, animated, sockets], no shadows / shadows: {counts:?}");
    assert_eq!(counts, [[23, 33, 69], [45, 65, 137]]);
}
