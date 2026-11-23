use exact_game_core::*;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Overlay(u32);
components! { looks: [Overlay], }
struct Scene;
impl Game for Scene {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
    fn view(_: &Read, v: &mut ViewTick) {
        assert_eq!(v.anchor("edge").unwrap().x, 3.);
        assert_eq!(v.safe_area().top, 4.);
        v.instance(&0u32).look(Overlay(7));
        v.camera(Camera::new(math::Pose::IDENTITY, Lens::orthographic(12.)));
    }
}

fn check(reconstruct: bool) {
    let sim = Sim::new::<Scene>((), 0, Identity::default()).unwrap();
    let mut view = View::new(
        ViewId(7),
        Size {
            width: 100.,
            height: 80.,
        },
        1.,
    )
    .with_anchor(
        "edge",
        Rect {
            x: 3.,
            ..Rect::default()
        },
    )
    .with_safe_area(Insets {
        top: 4.,
        ..Insets::default()
    });
    sim.view(&mut view, &Settings::default());
    let camera = view.camera().map(|(a, b)| (*a, b.copied()));
    let size = Size {
        width: 200.,
        height: 120.,
    };
    if reconstruct {
        view = View::new(view.id(), size, 2.);
    } else {
        view.resize(size, 2.);
    }
    assert_eq!(view.id(), ViewId(7));
    assert_eq!(view.size_pixels(), [400, 240]);
    assert_eq!(
        view.camera().map(|(a, b)| (*a, b.copied())),
        camera,
        "resize keeps camera"
    );
    assert_eq!(
        sim.view(&mut view, &Settings::default()).kept,
        1,
        "resize keeps overlay"
    );
}

#[test]
fn resize_preserves_view_state() {
    check(false);
}

#[test]
fn seeded_reconstructed_view_is_refused() {
    assert!(std::panic::catch_unwind(|| check(true)).is_err());
}
