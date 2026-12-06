use super::*;

#[test]
fn a_paused_shake_stops_requesting_frames_under_reduced_motion() {
    check_shake::<0, false>();
    check_shake::<1, false>();
    check_shake::<2, false>();
    check_shake::<0, true>();
}

#[test]
fn a_collapsed_paused_view_rests_and_recomputes_motion_when_it_reopens() {
    check_collapse::<0>();
    check_collapse::<1>();
    check_collapse::<2>();
}

mod shaking {
    use super::*;
    use exact_game_camera::{Director, Rig, Shake};
    use exact_game_core::{RigTick, Shot, WorldPose};

    #[derive(Clone, Copy, Default, exact_game_core::Data)]
    pub struct Paused {
        pub paused: bool,
    }
    #[derive(Clone)]
    struct Base<const MOVING: bool>;
    impl<const MOVING: bool> Rig for Base<MOVING> {
        fn step(&mut self, _: &Read, _: &RigTick) -> Shot {
            Shot::new(
                Camera::new(Pose::IDENTITY, Lens::orthographic(20.0)),
                false,
                MOVING,
            )
        }
        fn cut(&mut self) {}
        fn clone_rig(&self) -> Box<dyn Rig> {
            Box::new(self.clone())
        }
    }
    /// A paused world whose view shakes a base rig, directly or inside a wrapper.
    pub struct Shaking<const WRAPPER: u8, const MOVING: bool>;
    impl<const WRAPPER: u8, const MOVING: bool> Game for Shaking<WRAPPER, MOVING> {
        type Args = Paused;
        fn registration() -> Registration {
            Registration::new().pause("paused")
        }
        fn setup(w: &mut World, _: &Paused) {
            w.spawn((Transform(Pose::IDENTITY),));
        }
        fn tick(_: &mut World, _: &exact_game_core::Input, _: &Paused) {}
        fn view(w: &Read, v: &mut ViewTick) {
            let target = w.query::<&WorldPose>().iter().next().unwrap().0;
            v.rig(|| -> Box<dyn Rig> {
                let shake = Shake::new(Base::<MOVING>, target, |_: &Transform| 1.0, 3);
                match WRAPPER {
                    0 => Box::new(shake),
                    1 => Box::new(Blend::of(shake)),
                    2 => Box::new(Director::new(vec![Box::new(shake)], |_| 0)),
                    _ => unreachable!(),
                }
            });
        }
    }
}

/// A 64-point view of a paused shaking world, its renderer and its target.
fn shaking<const WRAPPER: u8, const MOVING: bool>() -> (
    exact_game_core::Sim,
    exact_game_core::View,
    Renderer,
    PresentTarget,
) {
    use exact_game_core::{Sim, Size, View};
    use exact_gpu_device::{Capabilities, Handle};

    let s = Sim::new::<shaking::Shaking<WRAPPER, MOVING>>(
        shaking::Paused { paused: true },
        1,
        Identity::default(),
    )
    .unwrap();
    let v = View::new(
        VIEW,
        Size {
            width: 64.0,
            height: 64.0,
        },
        1.0,
    );
    let target = PresentTarget::Surface {
        surface: SurfaceId(0),
        texture: Handle::new(0, 1),
    };
    (s, v, Renderer::new(Capabilities::default(), 1, 1), target)
}

fn check_shake<const WRAPPER: u8, const MOVING: bool>() {
    let (mut s, mut v, mut r, target) = shaking::<WRAPPER, MOVING>();
    for reduced_motion in [false, true, false] {
        let settings = Settings {
            reduced_motion,
            ..Settings::default()
        };
        r.advance(&mut s, &mut [&mut v], 0, &settings);
        assert_eq!(v.camera().unwrap().0.pose == Pose::IDENTITY, reduced_motion);
        r.frame(&s, &v, 1.0, target.clone());
        assert_eq!(
            r.wants_frame(&s, &v),
            MOVING || !reduced_motion,
            "reduced_motion={reduced_motion}, wrapper={WRAPPER}, moving base={MOVING}"
        );
        assert_eq!(s.tick(), Tick(0));
    }
}

/// A view whose safe area collapses holds its camera and rests, whatever its rig's
/// motion; reopened, it shows the rig's motion under the settings then in force.
fn check_collapse<const WRAPPER: u8>() {
    let (mut s, mut v, mut r, target) = shaking::<WRAPPER, false>();
    let collapsed = Insets {
        left: 64.0,
        ..Insets::default()
    };
    let mut draw = |v: &mut exact_game_core::View, safe: Insets, reduced_motion: bool| {
        v.set_safe_area(safe);
        let settings = Settings {
            reduced_motion,
            ..Settings::default()
        };
        r.advance(&mut s, &mut [&mut *v], 0, &settings);
        r.frame(&s, v, 1.0, target.clone());
        assert_eq!(s.tick(), Tick(0));
        (*v.camera().unwrap().0, r.wants_frame(&s, v))
    };
    let (shaken, moving) = draw(&mut v, Insets::default(), false);
    assert!(shaken.pose != Pose::IDENTITY && moving, "wrapper={WRAPPER}");
    for reduced_motion in [true, false] {
        assert_eq!(
            draw(&mut v, collapsed, reduced_motion),
            (shaken, false),
            "a collapsed view rests on its held camera: reduced_motion={reduced_motion}, \
             wrapper={WRAPPER}"
        );
    }
    let (camera, moving) = draw(&mut v, Insets::default(), false);
    assert!(
        camera.pose != Pose::IDENTITY && moving,
        "a reopened view shows the shake's motion again: wrapper={WRAPPER}"
    );
    draw(&mut v, collapsed, true);
    let (camera, moving) = draw(&mut v, Insets::default(), true);
    assert!(
        camera.pose == Pose::IDENTITY && !moving,
        "a view reopened under reduced motion rests unshaken: wrapper={WRAPPER}"
    );
}

/// Detaching one settled view of `n`, at its first, a middle or its final slot,
/// visits no peer, runs no peer's view and rewrites at most one index entry: the
/// entry of the view that takes the freed slot. Every other view keeps its slot.
/// The renderer visits at most three of the view's records, the next record
/// key and its blended orders.
#[cfg(debug_assertions)]
fn detach_work(seeded: bool) -> Result<Vec<String>, String> {
    let (mut readings, mut over) = (Vec::new(), Vec::new());
    for n in [8u32, 64] {
        for (place, at) in [("first", 0), ("middle", n / 2), ("final", n - 1)] {
            let mut session = facts_session();
            for index in 0..n {
                session.attach(ViewId(index), PORTRAIT, SCALE).unwrap();
            }
            session.advance(1).unwrap();
            for index in 0..n {
                session.frame(ViewId(index), 1.0).unwrap();
            }
            assert!(session.rest(false));
            if seeded {
                session.seed_shifted_view_removal();
            }
            let (visits, rewrites) = (session.view_visits(), session.view_index_rewrites());
            let forgotten = session.renderer_forget_visits();
            let callbacks = PORTRAIT_CALLBACKS.with(|count| count.get());
            let start = Instant::now();
            session.detach(ViewId(at)).unwrap();
            let elapsed = start.elapsed();
            let work = (
                session.view_visits() - visits,
                PORTRAIT_CALLBACKS.with(|count| count.get()) - callbacks,
                session.view_index_rewrites() - rewrites,
                session.renderer_forget_visits() - forgotten,
            );
            let reading = format!(
                "{n} views, {place} slot: {} visits, {} callbacks, {} index rewrites, \
                 {} renderer visits, {elapsed:?}",
                work.0, work.1, work.2, work.3
            );
            eprintln!("{reading}");
            let bound = usize::from(at != n - 1);
            if work.0 != 0 || work.1 != 0 || work.2 > bound || work.3 > 3 {
                over.push(format!("over the bound of 0, 0, {bound} and 3: {reading}"));
            }
            assert!(!session.wants());
            for index in (0..n).filter(|&index| index != at) {
                assert_eq!(session.view(ViewId(index)).unwrap().id(), ViewId(index));
            }
            readings.push(reading);
        }
    }
    if over.is_empty() {
        Ok(readings)
    } else {
        Err(over.join("\n"))
    }
}

#[cfg(debug_assertions)]
#[test]
fn detaching_any_settled_view_does_constant_peer_and_index_work() {
    detach_work(false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_shifted_view_removal_is_refused_by_the_detach_bound() {
    let refusal = detach_work(true).unwrap_err();
    for shifted in [
        "8 views, first slot: 0 visits, 0 callbacks, 7 index rewrites",
        "64 views, first slot: 0 visits, 0 callbacks, 63 index rewrites",
        "64 views, middle slot: 0 visits, 0 callbacks, 31 index rewrites",
    ] {
        assert!(refusal.contains(shifted), "{refusal}");
    }
}

/// Detaching one view of `n` while every other view is dirty, at its first, a
/// middle or its final slot, visits at most three dirty-list entries: the
/// detached view's, the entry moved into its place in the list, and the entry of
/// the last view, which takes the freed slot. Every remaining view still wakes,
/// the moved view last, through its remapped entry.
#[cfg(debug_assertions)]
fn dirty_detach_work(seeded: bool) -> Result<Vec<String>, String> {
    let (mut readings, mut over) = (Vec::new(), Vec::new());
    for n in [8u32, 64] {
        for (place, at) in [("first", 0), ("middle", n / 2), ("final", n - 1)] {
            for detached_dirty in [false, true] {
                let mut session = facts_session();
                for index in 0..n {
                    session.attach(ViewId(index), PORTRAIT, SCALE).unwrap();
                }
                session.advance(1).unwrap();
                for index in 0..n {
                    session.frame(ViewId(index), 1.0).unwrap();
                }
                assert!(session.rest(false));
                for index in (0..n).filter(|&index| detached_dirty || index != at) {
                    session
                        .resize_with_safe_area(ViewId(index), PORTRAIT, SCALE, NOTCH)
                        .unwrap();
                }
                if seeded {
                    session.seed_scanned_dirty_removal();
                }
                let (visits, peers) = (session.view_dirty_visits(), session.view_visits());
                let start = Instant::now();
                session.detach(ViewId(at)).unwrap();
                let elapsed = start.elapsed();
                let work = session.view_dirty_visits() - visits;
                let dirty = n - 1 + u32::from(detached_dirty);
                let reading = format!(
                    "{n} views, {dirty} dirty, {place} slot: {work} dirty-list visits, {} \
                     view visits, {elapsed:?}",
                    session.view_visits() - peers
                );
                eprintln!("{reading}");
                if work > 3 || session.view_visits() != peers {
                    over.push(format!("over the bound of 3 and 0: {reading}"));
                }
                let moved = ViewId(n - 1);
                let mut waking: Vec<_> = (0..n).filter(|&index| index != at).map(ViewId).collect();
                waking.sort_by_key(|&id| id == moved);
                for id in waking {
                    assert!(session.wants(), "{id:?} still wakes: {reading}");
                    assert!(session.wants_frame(id).unwrap(), "{id:?}: {reading}");
                    session.frame(id, 1.0).unwrap();
                }
                assert!(!session.wants(), "{reading}");
                readings.push(reading);
            }
        }
    }
    if over.is_empty() {
        Ok(readings)
    } else {
        Err(over.join("\n"))
    }
}

#[cfg(debug_assertions)]
#[test]
fn detaching_beside_dirty_views_touches_only_the_removed_and_moved_entries() {
    dirty_detach_work(false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_scanned_dirty_removal_is_refused_by_the_detach_bound() {
    let refusal = dirty_detach_work(true).unwrap_err();
    for scanned in [
        "8 views, 7 dirty, first slot: 7 dirty-list visits",
        "64 views, 63 dirty, first slot: 63 dirty-list visits",
        "64 views, 64 dirty, middle slot: 64 dirty-list visits",
    ] {
        assert!(refusal.contains(scanned), "{refusal}");
    }
}

#[test]
fn a_dirty_view_keeps_its_wake_after_an_earlier_slot_is_removed() {
    let mut session = facts_session();
    for index in 0..5 {
        session.attach(ViewId(index), PORTRAIT, SCALE).unwrap();
    }
    session.advance(1).unwrap();
    for index in 0..5 {
        session.frame(ViewId(index), 1.0).unwrap();
    }
    assert!(session.rest(false));
    for id in [ViewId(1), ViewId(4)] {
        session
            .resize_with_safe_area(id, PORTRAIT, SCALE, NOTCH)
            .unwrap();
    }
    session.detach(ViewId(1)).unwrap();
    assert!(session.wants());
    assert!(session.wants_frame(ViewId(4)).unwrap());
    session.frame(ViewId(4), 1.0).unwrap();
    assert!(!session.wants());
}

#[test]
fn a_detach_that_rewrites_shared_vertices_wakes_its_peers() {
    use exact_game_render_core::{
        Batch, Changes, Draw, GeometryId, Pass, Pipeline, PipelineId, Producer, Records, Registrar,
        Reported, Role, VertexFormat, ViewMath,
    };

    #[derive(Default)]
    struct Shared(Option<(PipelineId, GeometryId)>);
    impl Producer for Shared {
        fn register(&mut self, r: &mut Registrar<'_>) {
            const LAYOUT: &[VertexFormat] = &[VertexFormat::Float32x2];
            r.name("shared vertices");
            r.look::<ViewFacts>();
            r.shader("@vertex fn v(@location(0) p: vec2f) -> @builtin(position) vec4f { return vec4f(p,0.5,1.0); } @fragment fn f() -> @location(0) vec4f { return vec4f(1.0); }");
            let geometry = r.geometry(LAYOUT, vec![0; 24], None);
            let pipeline = r.pipeline(Pipeline::new(Role::Color, "v", LAYOUT).fragment("f"));
            self.0 = Some((pipeline, geometry));
        }
        fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
            for (owner, facts) in changes.of::<ViewFacts>() {
                if facts.is_some() {
                    out.set(owner, 0, Draw::new(0));
                } else {
                    out.remove(owner, 0);
                    out.vertices(self.0.unwrap().1, 0, &1f32.to_le_bytes().repeat(2));
                }
            }
        }
        fn draw(&self, _: Role, pass: &mut Pass<'_>) {
            let (pipeline, geometry) = self.0.unwrap();
            pass.draw(Batch::new(pipeline, geometry));
        }
        fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
    }
    // Detaching the first slot moves the last view into it; the final slot moves none.
    for detached in [0, 2] {
        let mut session = facts_session_with::<false>(|r| {
            r.add(Shared::default());
        });
        for index in 0..3 {
            session.attach(ViewId(index), PORTRAIT, SCALE).unwrap();
        }
        session.advance(1).unwrap();
        for index in 0..3 {
            session.frame(ViewId(index), 1.0).unwrap();
        }
        assert!(session.rest(false));
        session.detach(ViewId(detached)).unwrap();
        assert!(session.wants(), "shared vertices changed on detach");
        for id in (0..3).filter(|&id| id != detached).map(ViewId) {
            assert!(session.wants_frame(id).unwrap(), "{id:?} after {detached}");
            session.frame(id, 1.0).unwrap();
        }
        assert!(!session.wants());
    }
}
