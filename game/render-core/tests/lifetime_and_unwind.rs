//! Regression checks for view pose resets across simulation lifetimes and
//! unwind safety of moved-out renderer state on refusal panics.
use crate::common;
use common::*;
use exact_game_2d::{Atlas, Order, Sprite, Sprites};
use exact_game_core::math::{Pose, Vec2, Vec3};
use exact_game_core::*;
use exact_game_render_core::*;
use exact_gpu_device::{Capabilities, Command};
use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;

fn at_y(y: f32) -> Pose {
    Pose {
        translation: Vec3::new(0.0, y, 0.0),
        ..Pose::IDENTITY
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Tag(u32);

#[derive(Clone, Copy, Debug, PartialEq)]
struct OverlayMark(u32);

#[derive(Clone, Copy, Debug, PartialEq)]
struct ListedPost;

#[derive(Clone, Copy, Debug, PartialEq)]
struct UnlistedPost;

#[derive(Clone, Copy, Debug, PartialEq)]
struct WorldMark(u32);

#[derive(Clone, Copy, Debug, PartialEq)]
struct SiblingMark;

components! {
    saved: [Tag],
    looks: [OverlayMark, ListedPost, UnlistedPost, WorldMark, SiblingMark],
}

struct OverlayPoseGame;
impl Game for OverlayPoseGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list()).list(exact_game_2d::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn((Tag(0), Transform(Pose::IDENTITY)));
        w.spawn((Tag(1), Transform(at_y(10.0))));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
    fn view(w: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(64.0)));
        w.query::<&Tag>().for_each_entity(|entity, tag| {
            v.look(entity, Sprite::cell(0, Vec2::ONE).order(Order::Y));
            v.look(entity, OverlayMark(tag.0));
        });
    }
}

struct PoseWatcher {
    observed: Rc<RefCell<Vec<(Owner, Pose)>>>,
}
impl Producer for PoseWatcher {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("pose-watcher");
        r.look::<OverlayMark>();
        r.poses();
        r.pipeline(Pipeline::new(Role::DepthOnly, "vertex", &[]));
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, mark) in changes.of::<OverlayMark>() {
            match mark {
                Some(_) => {
                    let y = changes.pose(owner).translation.y.to_bits();
                    out.set(owner, 0, Draw::new(0).words([y, 0]));
                }
                None => {
                    out.remove(owner, 0);
                }
            }
        }
        for (owner, pose) in changes.changed_poses() {
            self.observed.borrow_mut().push((owner.clone(), *pose));
            if out.record(owner, 0).is_some() {
                out.set(
                    owner,
                    0,
                    Draw::new(0).words([pose.translation.y.to_bits(), 0]),
                );
            }
        }
    }
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, r: &mut Reported<'_>) {
        r.each(|_| Some(Placed::new([0.0; 4], 0.5)));
    }
}

fn entity_by_tag(sim: &Sim, tag: u32) -> Entity {
    let mut found = None;
    sim.world().query::<&Tag>().for_each_entity(|e, t| {
        if t.0 == tag {
            found = Some(e);
        }
    });
    found.expect("tagged entity")
}

fn sprite_sorts(r: &Renderer, sim: &Sim, v: &View) -> Vec<(Owner, u64)> {
    r.report(sim, v, 1.0)
        .seen
        .into_iter()
        .filter(|s| s.producer == "sprites")
        .map(|s| (s.owner, s.record.sort))
        .collect()
}

fn watcher_words(r: &Renderer, sim: &Sim, v: &View, owner: &Owner) -> u32 {
    r.report(sim, v, 1.0)
        .seen
        .into_iter()
        .find(|s| s.producer == "pose-watcher" && &s.owner == owner)
        .expect("pose-watcher record")
        .record
        .words[0]
}

#[test]
fn view_overlay_pose_subscribers_reset_across_sim_lifetime_change() {
    let mut sim1 = Sim::new::<OverlayPoseGame>((), 1, Identity::default()).unwrap();
    let e0 = entity_by_tag(&sim1, 0);
    let mut view = view_of(0, 64, 64);

    let observed = Rc::new(RefCell::new(Vec::new()));
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Sprites::new(Atlas::flat(1, 1, &[WHITE])));
    r.add(PoseWatcher {
        observed: observed.clone(),
    });

    // Save while e0 sits at Pose::IDENTITY, and build another save where e0 lacks WorldPose.
    r.advance(&mut sim1, &mut [&mut view], 0, &Settings::default());
    let save_identity = sim1.save();

    let mut sim_absent_src = Sim::load::<OverlayPoseGame>(&save_identity).unwrap();
    sim_absent_src.edit(|w| {
        w.remove::<Transform>(e0);
    });
    let save_absent = sim_absent_src.save();

    // Move e0 to y = 100.0 in Sim 1 and advance so overlay sort key and watcher record update.
    sim1.edit(|w| {
        w.require_mut::<Transform>(e0).0 = at_y(100.0);
    });
    r.advance(&mut sim1, &mut [&mut view], 1, &Settings::default());
    assert_eq!(
        watcher_words(&r, &sim1, &view, &Owner::Entity(e0)),
        100.0f32.to_bits()
    );
    let moved_sorts = sprite_sorts(&r, &sim1, &view);

    // Load a new Sim lifetime where e0 is back at Pose::IDENTITY.
    let mut sim2 = Sim::load::<OverlayPoseGame>(&save_identity).unwrap();
    observed.borrow_mut().clear();
    r.advance(&mut sim2, &mut [&mut view], 0, &Settings::default());

    let mut fresh = Renderer::new(Capabilities::default(), 1, 2);
    fresh.add(Sprites::new(Atlas::flat(1, 1, &[WHITE])));
    let mut fresh_sim = Sim::load::<OverlayPoseGame>(&save_identity).unwrap();
    let mut fresh_view = view_of(0, 64, 64);
    fresh.advance(
        &mut fresh_sim,
        &mut [&mut fresh_view],
        0,
        &Settings::default(),
    );
    let expected_identity_sorts = sprite_sorts(&fresh, &fresh_sim, &fresh_view);
    assert_ne!(moved_sorts, expected_identity_sorts);
    assert_eq!(
        sprite_sorts(&r, &sim2, &view),
        expected_identity_sorts,
        "overlay pose_order sort key must reset to Pose::IDENTITY on Sim lifetime load"
    );
    assert!(
        observed
            .borrow()
            .iter()
            .any(|(o, p)| o == &Owner::Entity(e0) && *p == Pose::IDENTITY),
        "wants_poses producer must be notified of Pose::IDENTITY on Sim lifetime load"
    );
    assert_eq!(
        watcher_words(&r, &sim2, &view, &Owner::Entity(e0)),
        0.0f32.to_bits()
    );

    // Move e0 to y = 100.0 again, then switch to a Sim where e0 has no WorldPose.
    sim2.edit(|w| {
        w.require_mut::<Transform>(e0).0 = at_y(100.0);
    });
    r.advance(&mut sim2, &mut [&mut view], 1, &Settings::default());
    assert_eq!(
        watcher_words(&r, &sim2, &view, &Owner::Entity(e0)),
        100.0f32.to_bits()
    );

    let mut sim3 = Sim::load::<OverlayPoseGame>(&save_absent).unwrap();
    observed.borrow_mut().clear();
    // Direct sync without re-running view also reorders pending view records and notifies watchers.
    sim3.present(&Settings::default());
    r.sync(&sim3, &[&view]);
    assert_eq!(
        sprite_sorts(&r, &sim3, &view),
        expected_identity_sorts,
        "overlay pose_order sort key must reset when loaded Sim omits WorldPose"
    );
    assert!(
        observed
            .borrow()
            .iter()
            .any(|(o, p)| o == &Owner::Entity(e0) && *p == Pose::IDENTITY),
        "wants_poses producer must be notified when loaded Sim omits WorldPose"
    );
    assert_eq!(
        watcher_words(&r, &sim3, &view, &Owner::Entity(e0)),
        0.0f32.to_bits()
    );
}

struct UnwindViewGame;
impl Game for UnwindViewGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
        if v.anchor("clear").is_some() {
            return;
        }
        if v.anchor("refuse").is_some() {
            v.instance("mark").look(OverlayMark(99));
            v.ordered_instance("exact.post").look(ListedPost);
            return;
        }
        if v.anchor("unlisted").is_some() {
            v.instance("mark").look(OverlayMark(1));
            v.ordered_instance("exact.post").look(ListedPost);
            v.ordered_instance("exact.post").look(UnlistedPost);
            return;
        }
        if v.anchor("initial").is_some() {
            v.instance("mark").look(OverlayMark(1));
            v.ordered_instance("exact.post").look(ListedPost);
        }
    }
}

fn with_flag(v: View, name: &str) -> View {
    v.with_anchor(name, Rect::default())
}

#[derive(Default)]
struct OverlayGuardProducer {
    payloads: std::collections::BTreeMap<(Option<ViewId>, Owner), (PayloadId, PoseRange)>,
}
impl Producer for OverlayGuardProducer {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("overlay-guard");
        r.look::<OverlayMark>();
        r.payload(4);
        r.pipeline(Pipeline::new(Role::DepthOnly, "vertex", &[]));
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, mark) in changes.of::<OverlayMark>() {
            let key = (out.view(), owner.clone());
            match mark {
                Some(OverlayMark(99)) => {
                    // Trigger a documented Records refusal while holding a live payload.
                    let (p, _) = *self.payloads.get(&key).expect("existing live payload");
                    out.free_payload(p);
                }
                Some(OverlayMark(n)) => {
                    let (p, run) = *self
                        .payloads
                        .entry(key)
                        .or_insert_with(|| (out.payload(&n.to_le_bytes()), out.poses(1)));
                    out.set(owner, 0, Draw::new(0).payload(p).poses(run));
                }
                None => {
                    out.remove(owner, 0);
                    if let Some((p, run)) = self.payloads.remove(&key) {
                        out.free_payload(p);
                        out.free_poses(run);
                    }
                }
            }
        }
    }
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, r: &mut Reported<'_>) {
        r.each(|_| Some(Placed::new([0.0; 4], 0.5)));
    }
}

struct MiniPost {
    active: std::collections::BTreeSet<ViewId>,
    forgotten: Rc<RefCell<Vec<ViewId>>>,
}
impl Producer for MiniPost {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("mini-post");
        r.look::<ListedPost>();
        r.post();
        r.passes(&["post"]);
        r.pipeline(Pipeline::new(Role::Color, "vertex", &[]).fragment("fragment"));
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        let Some(view) = out.view() else {
            return;
        };
        for (_, value) in changes.of::<ListedPost>() {
            if value.is_some() {
                self.active.insert(view);
            } else {
                self.active.remove(&view);
            }
        }
    }
    fn schedule(
        &mut self,
        view: ViewId,
        pixels: [u32; 2],
        _: bool,
        _: bool,
        _: bool,
    ) -> Option<Vec<ScheduledPass>> {
        if self.active.contains(&view) {
            Some(vec![
                ScheduledPass::color()
                    .named("scene")
                    .target(PassTarget::Color("scene", pixels)),
                ScheduledPass::color().named("post").reads(&["scene"]),
            ])
        } else {
            Some(Vec::new())
        }
    }
    fn forget_view(&mut self, view: ViewId) {
        self.active.remove(&view);
        self.forgotten.borrow_mut().push(view);
    }
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}

#[test]
fn refused_read_view_preserves_seat_for_forget_and_resync() {
    let mut sim = Sim::new::<UnwindViewGame>((), 1, Identity::default()).unwrap();
    let forgotten = Rc::new(RefCell::new(Vec::new()));
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(OverlayGuardProducer::default());
    r.add(MiniPost {
        active: Default::default(),
        forgotten: forgotten.clone(),
    });
    let mut host = Host::new(&[[64, 64], [64, 64], [64, 64]]);

    // Three views: v0 tests post_unlisted -> forget; v1 tests post_unlisted -> fix & resync;
    // v2 tests Records refusal in Producer::sync -> forget.
    let mut v0 = with_flag(view_of(0, 64, 64), "initial");
    let mut v1 = with_flag(view_of(1, 64, 64), "initial");
    let mut v2 = with_flag(view_of(2, 64, 64), "initial");
    r.advance(
        &mut sim,
        &mut [&mut v0, &mut v1, &mut v2],
        1,
        &Settings::default(),
    );
    for v in [&v0, &v1, &v2] {
        host.submit(&r.frame(&sim, v, 1.0, target(v.id().0, 1)))
            .unwrap();
    }

    // (a) Unlisted post refusal in hooks.check preserves v0's seat for forget().
    v0 = with_flag(v0, "unlisted");
    sim.view(&mut v0, &Settings::default());
    let err = catch_unwind(AssertUnwindSafe(|| r.sync(&sim, &[&v0]))).expect_err("unlisted post");
    assert!(err.downcast_ref::<String>().is_some());

    let removed_before = r.counters().records_removed;
    r.forget(ViewId(0));
    assert_eq!(
        r.counters().records_removed,
        removed_before + 1,
        "forget after refused read_view must still remove overlay records"
    );
    assert_eq!(*forgotten.borrow(), vec![ViewId(0)]);
    let next = r.frame(&sim, &v1, 1.0, target(1, 1));
    assert!(
        next.commands
            .iter()
            .any(|c| matches!(c, Command::Destroy(_, _))),
        "forget after refused read_view must still retire GPU post targets"
    );
    host.submit(&next).unwrap();

    // (b) Unlisted post refusal preserves v1's seat across fix and resync (no ghost records or targets).
    v1 = with_flag(v1, "unlisted");
    sim.view(&mut v1, &Settings::default());
    assert!(catch_unwind(AssertUnwindSafe(|| r.sync(&sim, &[&v1]))).is_err());

    // Remove both the overlay mark and post effect, then sync again.
    v1 = with_flag(v1, "clear");
    sim.view(&mut v1, &Settings::default());
    r.sync(&sim, &[&v1]);
    assert_eq!(
        r.report(&sim, &v1, 1.0).seen.len(),
        0,
        "removed overlay look must not survive as a ghost record after refused read_view"
    );
    let next = r.frame(&sim, &v1, 1.0, target(1, 1));
    assert!(
        next.commands
            .iter()
            .any(|c| matches!(c, Command::Destroy(_, _))),
        "clearing post after refused read_view must still retire GPU post targets"
    );
    host.submit(&next).unwrap();

    // (c) Records refusal inside read_looks preserves v2's seat for forget().
    v2 = with_flag(v2, "refuse");
    sim.view(&mut v2, &Settings::default());
    assert!(catch_unwind(AssertUnwindSafe(|| r.sync(&sim, &[&v2]))).is_err());

    let removed_before = r.counters().records_removed;
    r.forget(ViewId(2));
    assert_eq!(
        r.counters().records_removed,
        removed_before + 1,
        "forget after Producer::sync refusal must remove overlay records"
    );
    assert_eq!(*forgotten.borrow(), vec![ViewId(0), ViewId(2)]);
    let next = r.frame(&sim, &v1, 1.0, target(1, 1));
    assert!(
        next.commands
            .iter()
            .any(|c| matches!(c, Command::Destroy(_, _))),
        "forget after Producer::sync refusal must retire GPU post targets"
    );
    host.submit(&next).unwrap();
}

struct WorldUnwindGame;
impl Game for WorldUnwindGame {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn(Tag(0));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Tag>(w, |_, tag, out| {
            if tag.0 == 1 {
                out.look(WorldMark(1));
                out.look(SiblingMark);
            } else if tag.0 == 2 {
                out.look(WorldMark(99));
                out.look(SiblingMark);
            } else if tag.0 == 3 {
                out.look(WorldMark(99));
            }
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}

#[derive(Default)]
struct WorldGuardProducer {
    payloads: std::collections::BTreeMap<Owner, PayloadId>,
}
impl Producer for WorldGuardProducer {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("world-guard");
        r.look::<WorldMark>();
        r.payload(4);
        r.pipeline(Pipeline::new(Role::DepthOnly, "vertex", &[]));
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, mark) in changes.of::<WorldMark>() {
            match mark {
                Some(WorldMark(99)) => {
                    let p = *self
                        .payloads
                        .entry(owner.clone())
                        .or_insert_with(|| out.payload(&[1; 4]));
                    out.set(owner, 0, Draw::new(0).payload(p));
                    // Refusal: freeing a payload while a record still names it.
                    out.free_payload(p);
                }
                Some(WorldMark(n)) => {
                    let p = *self
                        .payloads
                        .entry(owner.clone())
                        .or_insert_with(|| out.payload(&n.to_le_bytes()));
                    out.set(owner, 0, Draw::new(0).payload(p));
                }
                None => {
                    out.remove(owner, 0);
                    if let Some(p) = self.payloads.remove(owner) {
                        out.free_payload(p);
                    }
                }
            }
        }
    }
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, r: &mut Reported<'_>) {
        r.each(|_| Some(Placed::new([0.0; 4], 0.5)));
    }
}

struct SiblingProducer;
impl Producer for SiblingProducer {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("sibling");
        r.look::<SiblingMark>();
        r.pipeline(Pipeline::new(Role::DepthOnly, "vertex", &[]));
    }
    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, mark) in changes.of::<SiblingMark>() {
            match mark {
                Some(_) => out.set(owner, 0, Draw::new(0)),
                None => {
                    out.remove(owner, 0);
                }
            }
        }
    }
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, r: &mut Reported<'_>) {
        r.each(|_| Some(Placed::new([0.0; 4], 0.5)));
    }
}

#[test]
fn refused_read_world_preserves_known_looks_across_restore() {
    let mut sim = Sim::new::<WorldUnwindGame>((), 1, Identity::default()).unwrap();
    let mut v = view_of(0, 64, 64);
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(WorldGuardProducer::default());
    r.add(SiblingProducer);

    // Checkpoint 0: no world looks.
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    sim.hold_confirmation();
    let cp_empty = sim.checkpoint();

    // Draw both WorldMark and SiblingMark in world scope.
    sim.edit(|w| w.query::<&mut Tag>().for_each(|mut t| t.0 = 1));
    r.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    assert_eq!(r.report(&sim, &v, 1.0).seen.len(), 2);

    // Trigger a refusal in incremental read_world (over == false).
    sim.edit(|w| w.query::<&mut Tag>().for_each(|mut t| t.0 = 2));
    sim.present(&Settings::default());
    assert!(catch_unwind(AssertUnwindSafe(|| r.sync(&sim, &[&v]))).is_err());

    // Restoring to empty checkpoint must still retire both previously drawn world looks.
    sim.restore(&cp_empty).unwrap();
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    assert_eq!(
        r.report(&sim, &v, 1.0).seen.len(),
        0,
        "world records must not survive as ghosts after refused incremental read_world"
    );

    // Also test unwind during starts_over (over == true): producer 0 panics before producer 1
    // retires its old SiblingMark from `given`.
    sim.edit(|w| w.query::<&mut Tag>().for_each(|mut t| t.0 = 1));
    r.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
    assert_eq!(r.report(&sim, &v, 1.0).seen.len(), 2);

    let mut sim_bad = Sim::new::<WorldUnwindGame>((), 2, Identity::default()).unwrap();
    sim_bad.edit(|w| w.query::<&mut Tag>().for_each(|mut t| t.0 = 3));
    sim_bad.present(&Settings::default());
    assert!(catch_unwind(AssertUnwindSafe(|| r.sync(&sim_bad, &[&v]))).is_err());

    sim.restore(&cp_empty).unwrap();
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    assert_eq!(
        r.report(&sim, &v, 1.0).seen.len(),
        0,
        "sibling world records must not survive as ghosts after refused starts_over read_world"
    );
}
