use exact_game_core::math::Pose;
use exact_game_core::*;

#[derive(Clone, Copy, Default, Data)]
struct Control {
    paused: bool,
    rig: bool,
    hand: bool,
}
components! { resources: [Control], }
#[derive(Clone, Default)]
struct Count {
    steps: u64,
    parameter: u64,
}
impl Rig for Count {
    fn step(&mut self, _: &Read, _: &RigTick) -> Shot {
        self.steps += 1;
        Shot::new(camera((self.steps + self.parameter) as f32), false, true)
    }
    fn cut(&mut self) {
        self.steps = 0;
    }
    fn clone_rig(&self) -> Box<dyn Rig> {
        Box::new(self.clone())
    }
}
fn camera(x: f32) -> Camera {
    let mut pose = Pose::IDENTITY;
    pose.translation.x = x;
    Camera::new(pose, Lens::orthographic(10.))
}
struct Scene;
impl Game for Scene {
    type Args = Control;
    fn registration() -> Registration {
        Registration::new().list(list()).pause("paused")
    }
    fn setup(w: &mut World, a: &Control) {
        w.insert_resource(*a);
    }
    fn tick(_: &mut World, _: &Input, _: &Control) {}
    fn view(w: &Read, v: &mut ViewTick) {
        let c = w.resource::<Control>();
        if c.rig {
            let rig = v.rig(Count::default);
            rig.parameter = if w.tick() == Tick(3) { 100 } else { 0 };
        } else {
            v.clear_rig();
        }
        if c.hand {
            v.camera(camera(w.tick().0 as f32));
        }
    }
}
fn scene(rig: bool, hand: bool) -> (Sim, View) {
    (
        Sim::new::<Scene>(
            Control {
                rig,
                hand,
                paused: false,
            },
            1,
            Identity::default(),
        )
        .unwrap(),
        View::new(
            ViewId(1),
            Size {
                width: 100.,
                height: 100.,
            },
            1.,
        ),
    )
}
fn advance(s: &mut Sim, v: &mut View, n: u64) {
    run_advance(s, &mut [v], n, &mut |s, vs| {
        for v in vs {
            s.view(v, &Settings::default());
        }
    });
}
fn first_batch(configure: impl Fn(&mut View)) {
    // Bound declared before the run: N steps, at N=8 and N=64, including cold attachment.
    for n in [8, 64] {
        for batch in [1, n] {
            let (mut s, mut v) = scene(true, false);
            configure(&mut v);
            for _ in 0..n / batch {
                advance(&mut s, &mut v, batch);
            }
            assert_eq!(
                v.camera().unwrap().0,
                &camera(n as f32),
                "cold attachment steps every tick"
            );
        }
    }
}
#[test]
fn a_fresh_view_steps_every_tick_without_a_zero_advance() {
    first_batch(|_| {});
}
fn early_pause(configure: impl Fn(&mut View)) {
    for batch in [1, 8] {
        let (mut s, mut v) = scene(true, false);
        configure(&mut v);
        s.input(InputEvent {
            at: Tick(3),
            player: Player(0),
            kind: InputKind::Arguments(data::encode(&Control {
                paused: true,
                ..Control::default()
            })),
        })
        .unwrap();
        for _ in 0..8 / batch {
            advance(&mut s, &mut v, batch);
        }
        assert_eq!(s.tick(), Tick(3));
        assert_eq!(
            v.camera().unwrap().0,
            &camera(103.),
            "last tick runs view before rig"
        );
    }
}
#[test]
fn an_early_pause_runs_view_before_the_last_step() {
    early_pause(|_| {});
}
fn restore_cut(configure: impl Fn(&mut View)) {
    let (mut s, mut v) = scene(true, false);
    configure(&mut v);
    s.hold_confirmation();
    advance(&mut s, &mut v, 100);
    let checkpoint = s.checkpoint();
    advance(&mut s, &mut v, 8);
    s.restore(&checkpoint).unwrap();
    s.view(&mut v, &Settings::default());
    assert_eq!(
        v.camera().unwrap().0,
        &camera(1.),
        "restore cuts abandoned motion"
    );
    assert!(
        v.camera().unwrap().1.is_none(),
        "restore clears abandoned cameras"
    );
}
#[test]
fn restore_without_a_sidecar_cuts_motion_and_cameras() {
    restore_cut(|_| {});
}
fn first_install(configure: impl Fn(&mut View)) {
    let (mut s, mut v) = scene(false, true);
    configure(&mut v);
    advance(&mut s, &mut v, 2);
    s.edit(|w| {
        let mut c = w.resource_mut::<Control>();
        c.rig = true;
        c.hand = false;
    });
    advance(&mut s, &mut v, 1);
    assert_eq!(
        v.camera().unwrap().1,
        Some(&camera(2.)),
        "first install preserves predecessor"
    );
}
#[test]
fn installing_the_first_rig_preserves_a_hand_camera_predecessor() {
    first_install(|_| {});
}
fn repeated_hand(configure: impl Fn(&mut View)) {
    let (mut s, mut v) = scene(false, true);
    configure(&mut v);
    advance(&mut s, &mut v, 2);
    for _ in 0..2 {
        s.view(&mut v, &Settings::default());
        assert_eq!(
            v.camera().unwrap().1,
            Some(&camera(1.)),
            "same tick preserves predecessor"
        );
    }
    advance(&mut s, &mut v, 1);
    assert_eq!(v.camera().unwrap().1, Some(&camera(2.)));
}
#[test]
fn repeated_hand_camera_reads_preserve_the_pair() {
    repeated_hand(|_| {});
}
fn wrong_keep(configure: impl Fn(&mut View), kind: u8) {
    let (mut s, mut v) = scene(true, false);
    configure(&mut v);
    s.hold_confirmation();
    advance(&mut s, &mut v, 100);
    let checkpoint = s.checkpoint();
    let kept = match kind {
        0 => {
            let (mut other, _) = scene(true, false);
            let mut view = View::new(
                ViewId(2),
                Size {
                    width: 100.,
                    height: 100.,
                },
                1.,
            );
            advance(&mut other, &mut view, 100);
            view.keep()
        }
        1 => {
            let (mut other, mut view) = scene(true, false);
            advance(&mut other, &mut view, 100);
            view.keep()
        }
        _ => {
            advance(&mut s, &mut v, 8);
            let kept = v.keep();
            s.restore(&checkpoint).unwrap();
            kept
        }
    };
    let before = v.camera().map(|(a, b)| (*a, b.copied()));
    let result = v.put_back(&s, kept);
    let reason = result.expect_err("invalid keep refused before mutation");
    assert!(reason.contains(["view mismatch", "history mismatch", "future keep"][kind as usize]));
    assert!(reason.contains("keep"));
    assert_eq!(v.camera().map(|(a, b)| (*a, b.copied())), before);
}
#[test]
fn another_views_keep_is_refused() {
    wrong_keep(|_| {}, 0);
}
#[test]
fn another_historys_keep_is_refused() {
    wrong_keep(|_| {}, 1);
}
#[test]
fn a_future_keep_is_refused() {
    wrong_keep(|_| {}, 2);
}

#[derive(Clone)]
struct Target(Entity);
impl Rig for Target {
    fn step(&mut self, w: &Read, _: &RigTick) -> Shot {
        Shot::new(
            camera(w.require::<Transform>(self.0).0.translation.x),
            false,
            true,
        )
    }
    fn cut(&mut self) {}
    fn clone_rig(&self) -> Box<dyn Rig> {
        Box::new(self.clone())
    }
}
struct Branch;
impl Game for Branch {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn view(w: &Read, v: &mut ViewTick) {
        let target = w.query::<&Transform>().iter().next().unwrap().0;
        v.rig(|| Target(target));
    }
}
fn abandoned_branch_transfer(configure: impl Fn(&mut View)) {
    let transform = |x| {
        let mut pose = Pose::IDENTITY;
        pose.translation.x = x;
        Transform(pose)
    };
    let mut sim = Sim::new::<Branch>((), 1, Identity::default()).unwrap();
    let mut view = View::new(
        ViewId(7),
        Size {
            width: 100.,
            height: 100.,
        },
        1.,
    );
    sim.hold_confirmation();
    let start = sim.checkpoint();
    let abandoned = sim.edit(|w| w.spawn(transform(10.)));
    sim.view(&mut view, &Settings::default());
    configure(&mut view);
    let kept = view.keep();
    sim.restore(&start).unwrap();
    let replacement = sim.edit(|w| w.spawn(transform(20.)));
    assert_eq!(
        replacement, abandoned,
        "the restored allocator reuses the exact entity id"
    );
    let loaded = Sim::load::<Branch>(&sim.save()).unwrap();
    let result = kept.transfer(&sim, &loaded);
    assert!(matches!(
        result,
        Err("boundary mismatch: keep the view at the source simulation's current boundary")
    ));
}
#[test]
fn a_keep_from_an_abandoned_branch_is_refused_across_a_load() {
    abandoned_branch_transfer(|_| {});
}

struct Prepared;
impl Game for Prepared {
    type Args = Control;
    fn registration() -> Registration {
        Scene::registration()
    }
    fn setup(w: &mut World, a: &Control) {
        Scene::setup(w, a);
    }
    fn tick(_: &mut World, _: &Input, _: &Control) {}
    fn view(w: &Read, v: &mut ViewTick) {
        v.rig(|| Count {
            steps: 0,
            parameter: w.tick().0,
        });
    }
}
fn future_configuration(configure: impl Fn(&mut View), mode: u8) {
    let (mut s, mut v) = scene(mode != 1 && mode != 2, mode == 2);
    if mode == 0 {
        s = Sim::new::<Prepared>(Control::default(), 1, Identity::default()).unwrap();
    }
    s.hold_confirmation();
    let start = s.checkpoint();
    if mode == 1 || mode == 4 {
        s.prepare_view(&mut v, &Settings::default());
    }
    let early = v.keep();
    s.step(100);
    configure(&mut v);
    match mode {
        0 => s.prepare_view(&mut v, &Settings::default()),
        1 => {
            s.edit(|w| w.resource_mut::<Control>().rig = true);
            s.view(&mut v, &Settings::default());
        }
        2 | 3 => {
            s.view(&mut v, &Settings::default());
        }
        4 => v.put_back(&s, early).unwrap(),
        _ => unreachable!(),
    }
    let kept = v.keep();
    s.restore(&start).unwrap();
    let before = v.camera().map(|(a, b)| (*a, b.copied()));
    assert_eq!(
        v.put_back(&s, kept),
        Err("future keep: use this view's keep at or before the world's tick")
    );
    assert_eq!(v.camera().map(|(a, b)| (*a, b.copied())), before);
}
#[test]
fn every_configuration_refuses_a_restore_before_it() {
    for mode in 0..5 {
        future_configuration(|_| {}, mode);
    }
}
fn immediate_restore(configure: impl Fn(&mut View)) {
    let (mut s, mut v) = scene(true, false);
    s.hold_confirmation();
    advance(&mut s, &mut v, 100);
    let checkpoint = s.checkpoint();
    let pair = v.camera().map(|(a, b)| (*a, b.copied()));
    let moving = v.rig_moving();
    s.restore(&checkpoint).unwrap();
    configure(&mut v);
    s.view(&mut v, &Settings::default());
    assert_eq!(
        v.camera().map(|(a, b)| (*a, b.copied())),
        pair,
        "same state keeps pair"
    );
    assert_eq!(v.rig_moving(), moving);
}
#[test]
fn restoring_the_shown_state_keeps_motion() {
    immediate_restore(|_| {});
}
#[derive(Clone, Default)]
struct Snap {
    at: f32,
    to: f32,
    fresh: bool,
}
impl Rig for Snap {
    fn step(&mut self, _: &Read, _: &RigTick) -> Shot {
        self.at = if self.fresh {
            self.to
        } else {
            self.at + (self.to - self.at) / 2.
        };
        self.fresh = false;
        Shot::new(camera(self.at), false, true)
    }
    fn cut(&mut self) {
        self.fresh = true;
    }
    fn clone_rig(&self) -> Box<dyn Rig> {
        Box::new(self.clone())
    }
}
struct Edited;
impl Game for Edited {
    type Args = Control;
    fn registration() -> Registration {
        Scene::registration()
    }
    fn setup(w: &mut World, a: &Control) {
        Scene::setup(w, a);
    }
    fn tick(_: &mut World, _: &Input, _: &Control) {}
    fn view(w: &Read, v: &mut ViewTick) {
        let to = if w.resource::<Control>().hand {
            10.
        } else {
            0.
        };
        v.rig(Snap::default).to = to;
    }
}
#[test]
fn restoring_an_edit_of_an_abandoned_line_cuts() {
    // Two edits of one checkpoint are two worlds at one tick, and each counts one edit: the
    // rig that settled in the second must start over in the first, where its target differs.
    let mut s = Sim::new::<Edited>(Control::default(), 1, Identity::default()).unwrap();
    let (_, mut v) = scene(true, false);
    s.hold_confirmation();
    advance(&mut s, &mut v, 100);
    let first = s.checkpoint();
    s.edit(|w| w.resource_mut::<Control>().hand = true);
    let abandoned = s.checkpoint();
    s.restore(&first).unwrap();
    s.edit(|w| w.resource_mut::<Control>().rig = true);
    s.view(&mut v, &Settings::default());
    assert_eq!(v.camera().unwrap().0, &camera(0.));
    s.restore(&abandoned).unwrap();
    s.view(&mut v, &Settings::default());
    assert_eq!(
        v.camera().unwrap().0,
        &camera(10.),
        "a checkpoint of another edit is another world: its restore cuts"
    );
}

fn run_advance(s: &mut Sim, views: &mut [&mut View], n: u64, each: &mut dyn FnMut(&Sim, &mut [&mut View])) {
    if TAPED {
        s.advance_around(views, n, &Settings::default(), each, &mut |_, _| true);
    } else {
        s.advance_views(views, n, &Settings::default(), each);
    }
}
