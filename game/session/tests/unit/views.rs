#[cfg(debug_assertions)]
use super::{ViewKey, ViewSlots};
use crate::{Origin, Session};
#[cfg(debug_assertions)]
use exact_game_core::Insets;
#[cfg(debug_assertions)]
use exact_game_core::View;
use exact_game_core::{Game, Identity, Input, Registration, ViewId, World};

struct Empty;

impl Game for Empty {
    type Args = ();

    fn registration() -> Registration {
        Registration::new()
    }

    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

struct Panning;

impl Game for Panning {
    type Args = ();

    fn registration() -> Registration {
        Registration::new()
    }

    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn view(read: &exact_game_core::Read, view: &mut exact_game_core::ViewTick) {
        use exact_game_core::math::Pose;
        use exact_game_core::{Camera, Lens};
        let mut pose = Pose::IDENTITY;
        pose.translation.x = read.tick().0 as f32;
        view.camera(Camera::new(pose, Lens::orthographic(4.0)));
    }
}

#[test]
fn the_settled_index_refuses_lost_frame_dirtiness() {
    fn redraw(discard: bool) -> Result<(), &'static str> {
        let mut session = Session::new(1, 0);
        session
            .make(|| {
                Ok(Origin::of::<Panning>(
                    Identity::default(),
                    vec![],
                    1,
                    |_| {},
                ))
            })
            .unwrap();
        let (a, b) = (ViewId(17), ViewId(91));
        for id in [a, b] {
            session.attach(id, [80.0, 100.0], 1.0).unwrap();
        }
        session.advance(2).unwrap();
        for id in [a, b] {
            session.frame(id, 1.0).unwrap();
        }
        assert!(session.rest(false));
        session.frame(a, 0.0).unwrap();
        if discard {
            session
                .view_slots
                .0
                .as_mut()
                .unwrap()
                .settle(session.renderer.as_ref().map(crate::Renderer::view_epoch));
        }
        assert!(session.wants_frame(a).unwrap());
        assert!(!session.wants_frame(b).unwrap());
        session
            .live(0)
            .unwrap()
            .draw
            .then_some(())
            .ok_or("the phase-zero frame owes a redraw")
    }
    redraw(false).unwrap();
    assert_eq!(redraw(true), Err("the phase-zero frame owes a redraw"));
}

fn empty<V: crate::ViewStorage>(mut session: Session<V>) -> Session<V> {
    session
        .make(|| Ok(Origin::of::<Empty>(Identity::default(), vec![], 1, |_| {})))
        .unwrap();
    session
}

#[test]
fn the_view_index_is_allocated_only_while_multiple_views_are_attached() {
    let mut session = empty(Session::new(1, 0));
    let (a, b) = (ViewId(17), ViewId(91));
    session.attach(a, [40.0, 30.0], 1.0).unwrap();
    assert!(session.view_slots.0.is_none());
    assert_eq!(session.view(a).unwrap().id(), a);
    assert_eq!(
        session.attach(a, [40.0, 30.0], 1.0).unwrap_err().code(),
        "E0105"
    );
    assert!(session.view_slots.0.is_none());
    session.attach(b, [40.0, 30.0], 1.0).unwrap();
    assert!(session.view_slots.0.is_some());
    assert_eq!(session.view(b).unwrap().id(), b);
    session.detach(a).unwrap();
    assert!(session.view_slots.0.is_none());
    assert_eq!(session.view(a).err().unwrap().code(), "E0107");
    assert_eq!(session.view(b).unwrap().id(), b);
}

#[test]
fn the_single_view_path_refuses_a_second_view_before_creating_an_index() {
    let mut session = empty(Session::new_single(1, 0));
    let (first, second) = (ViewId(17), ViewId(91));
    use std::mem::{size_of, size_of_val};
    assert_eq!(size_of_val(&session.view_slots), 0);
    assert_eq!(
        size_of::<Session>() - size_of::<Session<()>>(),
        2 * size_of::<usize>()
    );
    session.attach_single(first, [40.0, 30.0], 1.0).unwrap();
    let target = session.target(first).unwrap();
    session.made();
    let refusal = session
        .attach_single(second, [40.0, 30.0], 1.0)
        .unwrap_err();
    assert_eq!(refusal.code(), "E0105");
    assert_eq!(
        session
            .attach(second, [40.0, 30.0], 1.0)
            .unwrap_err()
            .code(),
        "E0105"
    );
    assert_eq!(session.target(first).unwrap(), target);
    assert!(session.made().commands.is_empty());
    session.detach(first).unwrap();
    session.attach_single(second, [40.0, 30.0], 1.0).unwrap();
    assert_eq!(session.view(second).unwrap().id(), second);
}

#[cfg(debug_assertions)]
#[test]
fn the_view_lookup_bound_refuses_a_linear_index() {
    struct LinearSlots(Vec<ViewKey>);

    impl ViewSlots for LinearSlots {
        fn get(&self, key: &ViewKey) -> Option<usize> {
            self.0.iter().position(|candidate| candidate == key)
        }

        fn insert(&mut self, _: ViewId, _: usize) {
            unreachable!()
        }
        fn remove(&mut self, _: ViewId, _: usize, _: &[View]) {
            unreachable!()
        }
        fn dirty_views(&self, _: u64) -> Option<&[usize]> {
            None
        }
        fn dirty(&mut self, _: usize) {}
        fn invalidate(&mut self) {}
        fn settle(&mut self, _: Option<u64>) {}
    }

    fn check(session: &mut Session, last: ViewId) -> Result<(), usize> {
        const KEY_COMPARISONS_PER_RESIZE: usize = 4;
        let before = session.view_lookup_work();
        session
            .resize_with_safe_area(
                last,
                [40.0, 30.0],
                1.0,
                Insets {
                    left: 2.0,
                    ..Insets::default()
                },
            )
            .unwrap();
        let compared = session.view_lookup_work() - before;
        if (1..=KEY_COMPARISONS_PER_RESIZE).contains(&compared) {
            Ok(())
        } else {
            Err(compared)
        }
    }

    for count in [8, 64] {
        let mut session = empty(Session::new(1, 0));
        let ids: Vec<_> = (0..count).map(|i| ViewId(u32::MAX - 1024 * i)).collect();
        for &id in &ids {
            session.attach(id, [40.0, 30.0], 1.0).unwrap();
        }
        let last = *ids.last().unwrap();
        check(&mut session, last).unwrap();
        session
            .resize_with_safe_area(last, [40.0, 30.0], 1.0, Insets::default())
            .unwrap();
        session.view_slots.0 = Some(Box::new(LinearSlots(
            ids.into_iter().map(ViewKey::new).collect(),
        )));
        assert_eq!(check(&mut session, last), Err(count as usize));
    }
}

#[test]
fn shared_payload_keeps_other_views_awake_after_the_writer_draws() {
    use exact_game_core::{Insets, Present, Read, Settings, ViewTick};
    use exact_game_render_core::{
        Changes, Draw, Pass, PayloadId, Pipeline, Producer, Records, Registrar, Reported, Role,
        VertexFormat, ViewMath,
    };

    #[derive(Clone, PartialEq)]
    struct Tint(u32);
    exact_game_core::components! { looks: [Tint] }
    struct Shared<const WORLD: bool>;
    impl<const WORLD: bool> Game for Shared<WORLD> {
        type Args = ();
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(_: &mut World, _: &()) {}
        fn tick(_: &mut World, _: &Input, _: &()) {}
        fn present(_: &Read, p: &mut Present, _: &Settings) {
            if WORLD {
                p.global(|out| {
                    out.instance("world").look(Tint(0));
                });
            }
        }
        fn view(_: &Read, view: &mut ViewTick) {
            if view.size_points().width == 80.0 {
                let left = view.safe_area().left as u32;
                view.instance("tint").look(Tint(left));
            }
            view.camera(exact_game_core::Camera::new(
                exact_game_core::math::Pose::IDENTITY,
                exact_game_core::Lens::orthographic(4.0),
            ));
        }
    }

    #[derive(Default)]
    struct Paint(Option<PayloadId>);
    impl Producer for Paint {
        fn register(&mut self, r: &mut Registrar<'_>) {
            r.name("shared tint");
            r.look::<Tint>();
            r.payload(4);
            r.pipeline(Pipeline::new(Role::Color, "v", &[VertexFormat::Float32x2]).fragment("f"));
        }
        fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
            for (owner, value) in changes.of::<Tint>() {
                if let Some(Tint(tint)) = value {
                    let payload = *self.0.get_or_insert_with(|| out.payload(&[0; 4]));
                    if *tint > 0 {
                        out.update_payload(payload, &tint.to_le_bytes());
                    }
                    out.set(owner, 0, Draw::new(0).payload(payload));
                }
            }
        }
        fn draw(&self, _: Role, _: &mut Pass<'_>) {}
        fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
    }

    fn rest<const WORLD: bool>(drop_invalidations: bool) -> bool {
        let mut session = Session::new(1, 0);
        session
            .make(|| {
                Ok(Origin::of::<Shared<WORLD>>(
                    Identity::default(),
                    vec![],
                    1,
                    |r| {
                        r.add(Paint::default());
                    },
                ))
            })
            .unwrap();
        let [a, b, c] = [ViewId(17), ViewId(91), ViewId(42)];
        for id in [a, b] {
            session.attach(id, [80.0, 100.0], 1.0).unwrap();
        }
        session.attach(c, [160.0, 100.0], 1.0).unwrap();
        session.advance(1).unwrap();
        for id in [a, b, c] {
            session.frame(id, 1.0).unwrap();
        }
        assert!(session.rest(false));
        session
            .resize_with_safe_area(
                a,
                [80.0, 100.0],
                1.0,
                Insets {
                    left: 16.0,
                    ..Insets::default()
                },
            )
            .unwrap();
        session.frame(a, 1.0).unwrap();
        assert!(!session.wants_frame(a).unwrap());
        assert!(session.wants_frame(b).unwrap());
        assert_eq!(session.wants_frame(c).unwrap(), WORLD);

        let last = if WORLD {
            assert!(!session.rest(false));
            session.frame(b, 1.0).unwrap();
            assert!(!session.wants_frame(b).unwrap());
            c
        } else {
            b
        };
        if drop_invalidations {
            session
                .view_slots
                .0
                .as_mut()
                .unwrap()
                .settle(session.renderer.as_ref().map(crate::Renderer::view_epoch));
        }
        let rested = session.rest(false);
        session.frame(last, 1.0).unwrap();
        assert!(session.rest(false));
        rested
    }

    assert!(!rest::<false>(false), "another overlay still needs to draw");
    assert!(
        !rest::<true>(false),
        "a world-scoped change still needs to draw"
    );
    assert!(
        rest::<false>(true),
        "dropping overlay invalidations loses a redraw"
    );
    assert!(
        rest::<true>(true),
        "dropping world invalidations loses a redraw"
    );
}

#[test]
fn an_undersized_pixel_target_is_refused_before_replacing_the_view() {
    use exact_game_2d::PixelArt;
    use exact_gpu_device::{Command, Kind};

    let mut session = Session::new_single(1, 0);
    let id = ViewId(0);
    session
        .make(|| {
            Ok(Origin::of::<Panning>(
                Identity::default(),
                vec![],
                1,
                |renderer| {
                    let grid = PixelArt::new([16, 8]).integer_scale([0, 0, 0, 255]);
                    renderer.add(exact_game_drift::sprites().pixel_art(grid.clone()));
                    grid.attach(renderer, ViewId(0));
                },
            ))
        })
        .unwrap();
    session.attach_single(id, [40.0, 30.0], 1.0).unwrap();
    let target = session.seat(id).unwrap().target;
    session.frame(id, 1.0).unwrap();
    assert_eq!(
        session.resize(id, [8.0, 8.0], 1.0).unwrap_err().code(),
        "E0272"
    );
    assert_eq!(session.seat(id).unwrap().target, target);
    assert_eq!(session.view(id).unwrap().size_pixels(), [40, 30]);
    assert!(session.made().commands.is_empty());
    let (frame, _) = session.frame(id, 1.0).unwrap();
    assert!(frame
        .commands
        .iter()
        .any(|c| matches!(c, Command::Present { .. })));
    assert_eq!(session.resize(id, [32.0, 16.0], 1.0).unwrap(), [32, 16]);
    assert_eq!(session.seat(id).unwrap().target.index, target.index + 1);
    let (frame, _) = session.frame(id, 1.0).unwrap();
    assert!(frame
        .commands
        .iter()
        .any(|c| matches!(c, Command::Destroy(Kind::Texture, old) if *old == target)));
}

#[test]
fn attaching_one_view_leaves_resting_peers_unrun() {
    for peers in [8, 64] {
        let mut session = Session::new(1, 0);
        session
            .make(|| {
                Ok(Origin::of::<Panning>(
                    Identity::default(),
                    vec![],
                    1,
                    |_| {},
                ))
            })
            .unwrap();
        let ids = (0..peers).map(ViewId);
        for id in ids.clone() {
            session.attach(id, [40.0, 30.0], 1.0).unwrap();
        }
        session.advance(1).unwrap();
        for id in ids.clone() {
            session.frame(id, 1.0).unwrap();
        }
        assert!(session.rest(false));
        let serials: Vec<_> = ids
            .clone()
            .map(|id| session.view(id).unwrap().looks().serial())
            .collect();
        let new = ViewId(peers);
        let start = std::time::Instant::now();
        session.attach(new, [40.0, 30.0], 1.0).unwrap();
        let elapsed = start.elapsed();
        assert!(session.wants_frame(new).unwrap());
        for (id, before) in ids.zip(serials) {
            assert_eq!(
                session.view(id).unwrap().looks().serial(),
                before,
                "view {id:?} reran"
            );
            assert!(!session.wants_frame(id).unwrap());
        }
        assert_eq!(session.view(new).unwrap().looks().serial(), 1);
        session.frame(new, 1.0).unwrap();
        assert!(session.rest(false));
        eprintln!("{peers} peers, one new callback, zero peer callbacks, {elapsed:?}");
    }
}

/// Geometry-user visits as a second view is attached, after the first view's
/// plain frame drew none of the renderer's world geometry.
#[cfg(debug_assertions)]
fn second_attach_geometry_visits(fault: Option<exact_game_render_core::RenderFault>) -> u64 {
    use exact_game_render_core::Renderer;
    let mut session = Session::new(1, 0);
    // A single-view renderer: the session's attach, not the constructor,
    // starts the record a second view's tracking begins from.
    let single = |generation, lifetime| Renderer::single(Default::default(), generation, lifetime);
    session
        .make_with(
            || {
                Ok(Origin::of::<Panning>(
                    Identity::default(),
                    vec![],
                    1,
                    |renderer| renderer.add(exact_game_drift::sprites()),
                ))
            },
            single,
        )
        .unwrap();
    if let Some(fault) = fault {
        session.renderer.as_mut().unwrap().inject(fault);
    }
    session.attach(ViewId(0), [40.0, 30.0], 1.0).unwrap();
    session.advance(1).unwrap();
    session.frame(ViewId(0), 1.0).unwrap();
    let visits = |session: &Session<_>| {
        let renderer = session.renderer.as_ref().unwrap();
        renderer.counters().geometry_user_visits
    };
    let before = visits(&session);
    session.attach(ViewId(1), [40.0, 30.0], 1.0).unwrap();
    visits(&session) - before
}

#[cfg(debug_assertions)]
#[test]
fn a_second_view_starts_tracking_from_what_the_first_views_plain_frame_drew() {
    use exact_game_render_core::RenderFault;
    assert_eq!(
        second_attach_geometry_visits(None),
        0,
        "the first view drew no world geometry"
    );
    assert!(
        second_attach_geometry_visits(Some(RenderFault::TrackingFromEveryGeometry)) > 0,
        "the seed counts the first view as drawing every registered geometry"
    );
}
