//! A window's embedder reads the same publication interface as a page.
use exact_game_core::*;
use exact_game_session::{Origin, Session};
#[derive(Clone, Copy, Data)]
struct Count(u32);
components! { resources: [Count] }
struct GameWithHud;
impl Game for GameWithHud {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list()).list(publish::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Count(19));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            let count = out.resource::<Count>(w).0;
            out.look(Publish::new(Publication::<u32>::named("count"), &count))
        });
    }
    fn view(_: &Read, _: &mut ViewTick) {}
}
#[test]
fn native_embedder_takes_the_current_hud_without_ticking() {
    let mut s = Session::new(1, 1);
    s.make(|| {
        Ok(Origin::of::<GameWithHud>(
            Identity::default(),
            data::encode(&()),
            0,
            |_| {},
        ))
    })
    .unwrap();
    s.attach(ViewId(0), [64.0, 64.0], 1.0).unwrap();
    let mut reader = s.publications();
    let mut current = None;
    s.take_publications(&mut reader, &mut |p| {
        current = Some((p.name(), data::decode::<u32>(p.bytes().unwrap()).unwrap()))
    })
    .unwrap();
    assert_eq!(current, Some(("count", 19)));
    assert_eq!(s.next_tick(), Some(Tick(0)));
}
