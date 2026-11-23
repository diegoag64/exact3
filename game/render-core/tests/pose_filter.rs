//! An opted-in producer does no filtering work for another producer's movers.
#![cfg(debug_assertions)]
use exact_game_core::math::Pose;
use exact_game_core::*;
use exact_game_render_core::*;
use exact_gpu_device::Capabilities;
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Item(u32);
#[derive(Clone, Copy, Debug, PartialEq)]
struct Still;
#[derive(Clone, Copy, Debug, PartialEq)]
struct Moving;
components! { saved: [Item], looks: [Still, Moving, Reorder], }
struct Scene;
impl Game for Scene {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new().list(list()).list(exact_game_2d::list())
    }
    fn setup(w: &mut World, n: &u32) {
        for i in 0..=*n {
            w.spawn((Item(i), Transform(Pose::IDENTITY)));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Item>(w, |_, i, out| {
            if i.0 == 0 {
                out.look(
                    exact_game_2d::Sprite::cell(0, exact_game_core::math::Vec2::ONE)
                        .order(exact_game_2d::Order::Y),
                );
            } else {
                out.look(Moving);
            }
        });
    }
    fn view(_: &Read, _: &mut ViewTick) {}
}
struct Probe(bool);
impl Producer for Probe {
    fn register(&mut self, r: &mut Registrar<'_>) {
        if self.0 {
            r.name("stationary");
            r.look::<Still>();
            r.poses();
        } else {
            r.name("movers");
            r.look::<Moving>();
        }
        r.pipeline(Pipeline::new(Role::DepthOnly, "vertex", &[]));
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        let owners: Vec<_> = if self.0 {
            c.of::<Still>().map(|(o, _)| o).collect()
        } else {
            c.of::<Moving>().map(|(o, _)| o).collect()
        };
        for o in owners {
            out.set(o, 0, Draw::new(0));
        }
        assert!(
            c.changed_poses().next().is_none(),
            "stationary producer receives no moves"
        );
    }
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}
fn unrelated(fault: Option<RenderFault>) {
    for n in [1000, 64000] {
        let mut s = Sim::new::<Scene>(n, 1, Identity::default()).unwrap();
        let mut r = Renderer::new(Capabilities::default(), 1, 1);
        r.add(exact_game_2d::Sprites::without_atlas());
        r.add(Probe(false));
        if let Some(f) = fault {
            r.inject(f);
        }
        r.advance(&mut s, &mut [], 0, &Settings::default());
        s.edit(|w| {
            w.query::<(&Item, &mut Transform)>().for_each(|(i, mut t)| {
                if i.0 != 0 {
                    t.0.translation.y = 1.;
                }
            })
        });
        let before = r.counters();
        r.advance(&mut s, &mut [], 1, &Settings::default());
        let probes = r.counters().producer_pose_probes - before.producer_pose_probes;
        let visits = r.counters().producer_pose_visits - before.producer_pose_visits;
        eprintln!("unrelated N={n}: probes={probes}, visits={visits}; bounds=0,0");
        assert_eq!((probes, visits), (0, 0), "unrelated mover work");
    }
}
#[test]
fn unrelated_movers_cost_zero_probes_and_visits() {
    unrelated(None);
}

#[test]
fn seeded_probe_of_every_mover_is_refused() {
    assert!(std::panic::catch_unwind(|| unrelated(Some(RenderFault::ProbeEveryMover))).is_err());
}

#[derive(Clone, Debug, PartialEq)]
struct Reorder(u32);
struct Reuse;
impl Game for Reuse {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .list(list())
            .list(exact_game_render_core::list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn(Item(0));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Item>(w, |_, item, out| {
            out.look(Reorder(item.0));
            for key in [0u32, 1] {
                let mut pose = Pose::IDENTITY;
                if key == 0 && item.0 == 2 {
                    pose.translation.y = 1.;
                }
                out.instance(&key).look(Moving).look(Place(pose));
            }
        });
    }
    fn view(_: &Read, _: &mut ViewTick) {}
}
#[derive(Default)]
struct Recycler(Vec<Owner>);
impl Producer for Recycler {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("reused slots");
        r.look::<Moving>();
        r.look::<Reorder>();
        r.poses();
        r.pipeline(Pipeline::new(Role::DepthOnly, "vertex", &[]));
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, _) in c.of::<Moving>() {
            out.set(owner, 0, Draw::new(0));
            self.0.push(owner.clone());
        }
        if c.of::<Reorder>().any(|(_, r)| r == Some(&Reorder(1))) {
            for owner in &self.0 {
                out.remove(owner, 0);
            }
            for owner in self.0.iter().rev() {
                out.set(owner, 0, Draw::new(0));
            }
        }
    }
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, _: &mut Reported<'_>) {}
}
#[test]
fn reused_instance_slots_keep_only_their_current_subscriptions() {
    let mut s = Sim::new::<Reuse>((), 1, Identity::default()).unwrap();
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Recycler::default());
    r.advance(&mut s, &mut [], 0, &Settings::default());
    for value in [1, 2] {
        s.edit(|w| w.query::<&mut Item>().for_each(|mut i| i.0 = value));
        let before = r.counters();
        r.advance(&mut s, &mut [], 1, &Settings::default());
        assert_eq!(
            r.counters().producer_pose_visits - before.producer_pose_visits,
            u64::from(value == 2),
            "only the moved instance is visited"
        );
    }
}
