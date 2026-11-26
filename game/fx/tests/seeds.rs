#![cfg(debug_assertions)]
mod common;
use exact_game_core::{
    math::{Pose, Vec3},
    Entity, Owner,
};
use exact_game_fx::{definition::*, *};

fn pose(x: f32) -> Pose {
    Pose {
        translation: Vec3::new(x, 0.0, 0.0),
        ..Pose::IDENTITY
    }
}
fn refused(f: impl FnOnce() + std::panic::UnwindSafe) {
    assert!(
        std::panic::catch_unwind(f).is_err(),
        "seed escaped its acceptance path"
    );
}

fn restore_check<T>(change: impl Fn(&mut Ring) -> T) {
    let mut ring = Ring::new(8);
    ring.sample(Tick(1), Tick(0), pose(1.0), 65536, false);
    ring.sample(Tick(2), Tick(1), pose(2.0), 32768, false);
    let kept = [
        ring.entry(Tick(1)).unwrap().payload(),
        ring.entry(Tick(2)).unwrap().payload(),
    ];
    ring.sample(Tick(6), Tick(2), pose(6.0), 16384, false);
    change(&mut ring);
    for tick in 1..=6 {
        let expected = if tick <= 2 {
            Some(kept[tick as usize - 1])
        } else {
            None
        };
        assert_eq!(
            ring.entry(Tick(tick)).map(Entry::payload),
            expected,
            "restore retains only justified entries"
        );
    }
}
#[test]
fn law3_three_restores_keep_the_least_tick() {
    restore_check(|ring| {
        for tick in [5, 4, 6] {
            ring.restore(Some(Tick(tick)));
        }
    });
}
#[test]
fn seeded_cleared_ring_frontier_and_latest_restore_are_refused() {
    refused(|| restore_check(|r| r.restore(None)));
    refused(|| restore_check(|r| r.restore(Some(Tick(6)))));
    refused(|| restore_check(|_| {}));
}
fn work_check(mut writes: impl FnMut(&mut Ring, Tick)) {
    for count in [2, 64] {
        for _ in 0..count {
            let mut ring = Ring::new(8);
            ring.sample(Tick(1), Tick(0), pose(0.0), 65536, false);
            ring.reset_work();
            for tick in 2..9 {
                writes(&mut ring, Tick(tick));
            }
            assert_eq!(ring.writes(), 0, "rest writes nothing");
            ring.sample(Tick(1000), Tick(8), pose(1.0), 32768, false);
            assert!(
                ring.writes() <= ring.capacity() as u64,
                "capacity bounds fills"
            );
        }
    }
}
#[test]
fn seeded_rest_writes_are_refused_at_both_sizes() {
    work_check(|r, t| r.sample(t, Tick(t.0 - 1), pose(0.0), 65536, false));
    refused(|| work_check(|r, t| r.sample(t, Tick(t.0 - 1), pose(0.0), 65536, true)));
}
fn budget_check(admit_rows: impl Fn(&mut [Candidate], u32) -> Vec<bool>) {
    for budget in [256, 4096] {
        let owner = |index| {
            Owner::Entity(Entity {
                index,
                generation: 0,
            })
        };
        let mut rows = [
            Candidate {
                owner: owner(2),
                part: 0,
                slots: budget,
                rings: 0,
            },
            Candidate {
                owner: owner(1),
                part: 0,
                slots: budget,
                rings: 0,
            },
        ];
        let admitted = admit_rows(&mut rows, budget);
        let accepted: Vec<_> = rows
            .iter()
            .zip(admitted)
            .filter_map(|(r, yes)| yes.then_some(r.owner.clone()))
            .collect();
        assert_eq!(accepted, [owner(1)], "owner order admission");
    }
}
#[test]
fn seeded_arrival_order_admission_is_refused() {
    budget_check(|rows, budget| admit(rows, budget, 0));
    refused(|| budget_check(|_, _| vec![true, false]));
}
fn density_check(admit_draw: impl Fn(u32, u32) -> bool) {
    for density in [0, 1, 16384, 32768, 65535, 65536] {
        for word in [0, 65535, 65536, 0x3fff_ffff, 0x4000_0000, 0xffff_ffff] {
            assert_eq!(
                admit_draw(word, density),
                (word >> 16) < density,
                "integer density"
            );
        }
    }
}
#[test]
fn seeded_fraction_admission_is_refused() {
    density_check(fx_admit);
    refused(|| {
        density_check(|word, density| word as f32 / (u32::MAX as f32) < density as f32 / 65536.0)
    });
}
#[test]
fn seeded_current_density_and_extent_scaled_velocity_are_refused() {
    let table = common::table(128);
    let who = common::owner();
    let small = Emit::burst(Id(0));
    let large = small.clone().extent(2.0).density(0.0);
    let mut ring = Ring::new(44);
    ring.sample(Tick(0), Tick(0), Pose::IDENTITY, 65536, false);
    ring.sample(Tick(18), Tick(17), Pose::IDENTITY, 0, false);
    let read = |look, history| {
        Particles {
            effect: table.effect(Id(0)).unwrap(),
            look,
            owner: &who,
            pose: Pose::IDENTITY,
            ring: history,
            dimensions: 3,
        }
        .at(
            0,
            Time {
                tick: Tick(18),
                phase: 0,
            },
        )
        .unwrap()
    };
    let a = read(&small.now, Some(&ring)).unwrap();
    let b = read(&large.now, Some(&ring)).unwrap();
    assert_eq!(a.velocity, b.velocity);
    assert_eq!(a.size, b.size);
    refused(|| {
        assert_eq!(
            read(&large.now, None).as_ref().map(|p| p.velocity),
            Some(a.velocity),
            "birth density"
        )
    });
    refused(|| {
        assert_eq!(
            b.velocity * 2.0,
            a.velocity,
            "extent does not scale velocity"
        )
    });
}
#[test]
fn seeded_scope_tick_seed_is_refused() {
    let who = common::owner();
    let look = Emit::stream(Id(0)).since(Tick(40));
    let seed = look.now.seed_word(&who);
    assert_eq!(seed, look.clone().now.seed_word(&who));
    refused(|| assert_eq!(seed ^ fx_mix(50), seed, "scope tick is not the cause"));
}
#[test]
fn seeded_every_law13_refusal_removed_is_refused() {
    let valid = Effect::burst(1).life(1);
    for bad in [
        Effect::rate(40000.0),
        valid.life(0),
        valid.life_ticks(0.5),
        valid.jitter(-1.0),
        valid.life(3600).jitter(1.0),
        Effect::burst(16385),
        Effect::rate(15360.0 / 16777216.0),
        valid.drag(f32::NAN),
        valid.picture(4, 1),
    ] {
        let check = |effect: Effect| {
            assert!(
                Table::build(&[Named::new("refusal", effect.definition())], 60, 4).is_err(),
                "invalid table must be refused"
            )
        };
        check(bad);
        refused(|| check(valid));
    }
}
