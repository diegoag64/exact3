//! Owner and part order is independent of the history that allocated records.
use exact_game_core::math::Pose;
use exact_game_core::*;
use exact_game_render_core::*;
use exact_gpu_device::Capabilities;

#[derive(Clone, Debug, PartialEq)]
struct Parts(Vec<u32>);
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct State {
    value: u32,
}
components! { saved: [State], looks: [Parts], }
struct Scene;
impl Game for Scene {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, n: &u32) {
        for _ in 0..*n {
            w.spawn((State { value: 0 }, Transform(Pose::IDENTITY)));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<State>(w, |_, s, out| {
            out.look(Parts(match s.value {
                0 => vec![2],
                1 => vec![2, 0, 1],
                2 => vec![0, 1, 2],
                _ => vec![],
            }));
        });
    }
    fn view(_: &Read, v: &mut ViewTick) {
        v.camera(Camera::new(Pose::IDENTITY, Lens::orthographic(16.0)));
    }
}
struct Probe(bool);
impl Producer for Probe {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("parts");
        r.look::<Parts>();
        if self.0 {
            r.poses();
        }
        r.pipeline(Pipeline::new(Role::DepthOnly, "vertex", &[]));
    }
    fn sync(&mut self, c: &Changes<'_>, out: &mut Records<'_>) {
        for (owner, parts) in c.of::<Parts>() {
            for part in 0..3 {
                if !parts.is_some_and(|p| p.0.contains(&part)) {
                    out.remove(owner, part);
                }
            }
            if let Some(parts) = parts {
                for &part in &parts.0 {
                    out.set(owner, part, Draw::new(7).words([part, 0]));
                }
            }
        }
        for (owner, pose) in c.changed_poses() {
            if let Some(record) = out.record(owner, 2) {
                out.set(
                    owner,
                    2,
                    Draw::new(7 + pose.translation.x.to_bits() as u64).words(record.words),
                );
            }
        }
    }
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, _: &ViewMath, r: &mut Reported<'_>) {
        r.each(|_| Some(Placed::new([0.; 4], 0.5)));
    }
}
fn ordered(fault: bool) {
    let mut sim = Sim::new::<Scene>(4, 1, Identity::default()).unwrap();
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Probe(false));
    #[cfg(debug_assertions)]
    if fault {
        r.inject(RenderFault::TieBySlot);
    }
    let _ = fault;
    let mut v = View::new(
        ViewId(0),
        Size {
            width: 64.,
            height: 64.,
        },
        1.,
    );
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    sim.edit(|w| {
        w.query::<&mut State>().for_each(|mut s| s.value = 1);
    });
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    let entries = |r: &Renderer, sim: &Sim, v: &View| {
        r.report(sim, v, 1.)
            .seen
            .into_iter()
            .map(|s| (s.owner, s.record.words[0]))
            .collect::<Vec<_>>()
    };
    let live = entries(&r, &sim, &v);
    let mut expected = live.clone();
    expected.sort();
    assert_eq!(live, expected, "order follows owner then part");
    let cp = sim.checkpoint();
    sim.edit(|w| {
        w.query::<&mut State>().for_each(|mut s| s.value = 3);
    });
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    sim.restore(&cp).unwrap();
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    assert_eq!(entries(&r, &sim, &v), live, "restore order");
    r.rebuild(2);
    assert_eq!(entries(&r, &sim, &v), live, "rebuild order");
    let mut fresh = Renderer::new(Capabilities::default(), 1, 2);
    fresh.add(Probe(false));
    sim.edit(|w| {
        w.query::<&mut State>().for_each(|mut s| s.value = 2);
    });
    fresh.sync(&sim, &[]); // Present before comparing the third construction history.
    fresh.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    assert_eq!(entries(&fresh, &sim, &v), live, "fresh order");
}
#[test]
fn equal_keys_follow_owner_and_part_through_three_histories() {
    ordered(false);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_slot_ties_are_refused() {
    assert!(std::panic::catch_unwind(|| ordered(true)).is_err());
}

#[cfg(debug_assertions)]
fn pose_cost(fault: Option<RenderFault>, ask: bool) {
    for n in [1000, 64000] {
        let mut sim = Sim::new::<Scene>(n, 1, Identity::default()).unwrap();
        let mut r = Renderer::new(Capabilities::default(), 1, 1);
        r.add(Probe(ask));
        if let Some(fault) = fault {
            r.inject(fault);
        }
        let mut v = View::new(
            ViewId(0),
            Size {
                width: 64.,
                height: 64.,
            },
            1.,
        );
        r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
        let mut ids = Vec::new();
        sim.world()
            .query::<&State>()
            .for_each_entity(|e, _| ids.push(e));
        sim.edit(|w| {
            for i in 0..10 {
                w.require_mut::<Transform>(ids[i * n as usize / 10])
                    .0
                    .translation
                    .x = 1.;
            }
        });
        let before = r.counters();
        r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
        let after = r.counters();
        let visits = after.producer_pose_visits - before.producer_pose_visits;
        let probes = after.producer_pose_probes - before.producer_pose_probes;
        let records = after.records_written - before.records_written;
        let bytes = after.bytes_uploaded - before.bytes_uploaded;
        eprintln!("R1/R2 N={n} moved=10 ask={ask}: probes={probes} visits={visits} records={records} marked={bytes}; bound=52000");
        assert_eq!(visits, if ask { 10 } else { 0 }, "producer pose visits");
        assert_eq!(probes, if ask { 10 } else { 0 }, "producer pose probes");
        assert_eq!(records, if ask { 10 } else { 0 });
        assert!(bytes <= 52000, "order update is bounded by chunks");
        let before = r.counters();
        r.advance(&mut sim, &mut [&mut v], 1, &Settings::default());
        assert_eq!(
            r.counters().producer_pose_visits,
            before.producer_pose_visits,
            "rest visits"
        );
    }
}
#[cfg(debug_assertions)]
#[test]
fn poses_and_order_cost_only_ten_moves_at_two_sizes() {
    pose_cost(None, true);
    pose_cost(None, false);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_pose_scan_is_refused() {
    assert!(std::panic::catch_unwind(|| pose_cost(Some(RenderFault::PoseScan), true)).is_err());
}

#[cfg(debug_assertions)]
#[test]
fn seeded_order_suffix_rewrite_is_refused() {
    assert!(
        std::panic::catch_unwind(|| pose_cost(Some(RenderFault::OrderToItsEnd), true)).is_err()
    );
}

struct Owners;
fn boundary_owners() -> Vec<Owner> {
    let mut owners = vec![
        Owner::Entity(Entity {
            index: 524_288,
            generation: 0,
        }),
        Owner::Entity(Entity {
            index: 0,
            generation: 0,
        }),
        Owner::Entity(Entity {
            index: 1,
            generation: 0,
        }),
    ];
    for key in [237u32, 306] {
        owners.push(Owner::Instance {
            scope: (0, 0),
            key: key.to_le_bytes().to_vec().into(),
        });
    }
    for key in ["347", "323"] {
        let mut bytes = (key.len() as u32).to_le_bytes().to_vec();
        bytes.extend(key.as_bytes());
        owners.push(Owner::Instance {
            scope: (0, u32::MAX),
            key: bytes.into(),
        });
    }
    owners
}
impl Producer for Owners {
    fn register(&mut self, r: &mut Registrar<'_>) {
        Probe(false).register(r);
    }
    fn sync(&mut self, _: &Changes<'_>, out: &mut Records<'_>) {
        for owner in boundary_owners() {
            out.set(&owner, 0, Draw::new(0));
        }
    }
    fn draw(&self, _: Role, _: &mut Pass<'_>) {}
    fn report(&self, v: &ViewMath, r: &mut Reported<'_>) {
        Probe(false).report(v, r);
    }
}
#[test]
fn entity_indexes_and_colliding_instance_keys_keep_their_full_canonical_order() {
    let mut sim = Sim::new::<Scene>(1, 1, Identity::default()).unwrap();
    let mut r = Renderer::new(Capabilities::default(), 1, 1);
    r.add(Owners);
    let mut v = View::new(
        ViewId(0),
        Size {
            width: 64.,
            height: 64.,
        },
        1.,
    );
    r.advance(&mut sim, &mut [&mut v], 0, &Settings::default());
    let seen: Vec<_> = r
        .report(&sim, &v, 1.)
        .seen
        .into_iter()
        .map(|s| s.owner)
        .collect();
    let owners = boundary_owners();
    assert_eq!(
        seen,
        vec![
            owners[1].clone(),
            owners[2].clone(),
            owners[0].clone(),
            owners[4].clone(),
            owners[3].clone(),
            owners[6].clone(),
            owners[5].clone()
        ]
    );
}
