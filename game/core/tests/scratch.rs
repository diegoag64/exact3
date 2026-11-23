use exact_game_core::*;

#[derive(Default)]
struct Buffer(Vec<u64>);
impl Scratch for Buffer {
    fn clear(&mut self) {
        self.0.clear();
    }
}
#[derive(Default)]
struct Leaking(u64);
impl Scratch for Leaking {
    fn clear(&mut self) {}
}
#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Total(u64);
components! { resources: [Total] }
struct Example;
impl Game for Example {
    type Args = bool;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &bool) {
        w.insert_resource(Total(0));
    }
    fn tick(w: &mut World, _: &Input, bad: &bool) {
        w.with_scratch::<Buffer, _>(|w, buffer| {
            assert!(buffer.0.is_empty());
            buffer.0.push(w.tick().0);
            w.resource_mut::<Total>().0 += buffer.0[0];
        });
        w.with_scratch::<Buffer, _>(|w, buffer| {
            assert_eq!(buffer.0, [w.tick().0]);
        });
        if *bad {
            w.with_scratch::<Leaking, _>(|w, buffer| {
                w.resource_mut::<Total>().0 += buffer.0;
                buffer.0 += 1;
            });
        }
    }
}

#[cfg(debug_assertions)]
struct CostGame;
#[cfg(debug_assertions)]
impl Game for CostGame {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &u32) {}
    fn tick(w: &mut World, _: &Input, n: &u32) {
        if w.tick().0.is_multiple_of(2) {
            for _ in 0..4 {
                w.with_scratch::<Buffer, _>(|_, v| v.0.resize(*n as usize, 0));
            }
        }
    }
}
#[test]
#[cfg(debug_assertions)]
fn clearing_cost_is_one_per_used_type_and_zero_when_unused() {
    // Bound before the run: four uses in each even tick clear once; odd ticks clear none.
    for size in [8, 64] {
        for seed in [false, true] {
            let mut sim = Sim::new::<CostGame>(size, 1, Identity::default()).unwrap();
            if seed {
                sim.inject(Fault::RepeatedScratchClear);
            }
            sim.step(8);
            assert_eq!(sim.counters().scratch_clears() <= 4, !seed);
        }
    }
}
fn start(bad: bool) -> Sim {
    Sim::new::<Example>(bad, 7, Identity::default()).unwrap()
}
#[test]
fn scratch_clears_once_and_survives_restore_load_and_separate_sims() {
    let (mut a, mut b) = (start(false), start(false));
    a.hold_confirmation();
    a.step(3);
    b.step(3);
    let checkpoint = a.checkpoint();
    let bytes = a.save();
    let mut loaded = Sim::load::<Example>(&bytes).unwrap();
    for _ in 0..8 {
        a.step(1);
        b.step(1);
        loaded.step(1);
        assert_eq!(a.hash(), b.hash());
        assert_eq!(a.hash(), loaded.hash());
    }
    a.restore(&checkpoint).unwrap();
    a.step(8);
    assert_eq!(a.hash(), b.hash());
    assert_eq!(start(false).world().resource::<Total>().0, 0);
}
#[test]
#[cfg(debug_assertions)]
fn proof_accepts_cleared_scratch_and_names_the_leaking_seed() {
    start(false).prove_scratch(8).unwrap();
    let found = start(true).prove_scratch(8).unwrap_err();
    assert_eq!(found.tick, Tick(1));
    assert!(found.to_string().contains("Leaking"));
    assert!(found.to_string().contains("clear"));
}

#[cfg(debug_assertions)]
mod delayed_proof {
    use super::*;
    #[derive(Clone, Copy)]
    struct Delayed(u64);
    mod delayed {
        use super::*;
        components! { derived: [Delayed] }
    }
    impl Rebuild for Delayed {
        const READS: &'static [u64] = &[Transform::ID];
        fn rebuild(w: &mut World, _: Cleared<'_>) {
            let entities: Vec<_> = w.query::<&Transform>().iter().map(|r| r.0).collect();
            for e in entities {
                w.insert(e, Delayed(0));
            }
        }
    }
    struct Delay;
    impl Game for Delay {
        type Args = bool;
        fn registration() -> Registration {
            Registration::new().list(list()).list(delayed::list())
        }
        fn setup(w: &mut World, _: &bool) {
            w.insert_resource(Total(0));
            w.spawn((Transform::default(), Delayed(0)));
        }
        fn tick(w: &mut World, _: &Input, cancel: &bool) {
            w.with_scratch::<Leaking, _>(|w, s| {
                let (e, n) = w
                    .query::<&Delayed>()
                    .iter()
                    .map(|(e, d)| (e, d.0))
                    .next()
                    .unwrap();
                w.resource_mut::<Total>().0 = if *cancel { n - s.0 } else { n };
                w.require_mut::<Delayed>(e).0 = if *cancel { n + 1 } else { s.0 };
                s.0 += 1;
            });
        }
    }
    #[test]
    #[cfg(debug_assertions)]
    fn seeded_delayed_derived_leak_is_refused() {
        let mut s = Sim::new::<Delay>(false, 1, Identity::default()).unwrap();
        let found = s.prove_scratch(4).unwrap_err();
        assert_eq!(found.tick, Tick(2));
        assert!(found.to_string().contains("Leaking"));
    }
    #[test]
    fn seeded_cancelling_derived_leak_is_refused() {
        let mut s = Sim::new::<Delay>(true, 1, Identity::default()).unwrap();
        let found = s.prove_scratch(4).unwrap_err();
        assert_eq!(found.tick, Tick(1));
        assert!(found.to_string().contains("Leaking"));
    }
}

#[test]
#[cfg(debug_assertions)]
#[ignore = "requires a scratch snapshot contract for exact failure attribution"]
fn a_failed_proof_names_only_scratch_whose_reset_changes_the_hash() {
    let found = start(true).prove_scratch(8).unwrap_err();
    assert_eq!(found.types, [std::any::type_name::<Leaking>()]);
}
