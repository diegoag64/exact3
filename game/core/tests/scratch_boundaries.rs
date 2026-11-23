use exact_game_core::*;
use std::panic::{catch_unwind, AssertUnwindSafe};

#[derive(Default)]
struct Buffer(Vec<u64>);
impl Scratch for Buffer {
    fn clear(&mut self) {
        self.0.clear();
    }
}
#[derive(Clone, Copy, Data)]
struct Total(u64);
#[derive(Clone, Copy)]
struct Cache(u64);
components! { resources: [Total], derived: [Cache] }
impl Rebuild for Cache {
    const READS: &'static [u64] = &[Transform::ID];
    fn rebuild(w: &mut World, _: Cleared<'_>) {
        w.with_scratch::<Buffer, _>(|w, b| {
            assert!(b.0.is_empty(), "rebuild reads prior scratch");
            b.0.push(3);
            let all: Vec<_> = w.query::<&Transform>().iter().map(|r| r.0).collect();
            for e in all {
                w.insert(e, Cache(0));
            }
        });
    }
}
struct Example;
impl Game for Example {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Total(0));
        w.spawn((Transform::default(),));
    }
    fn tick(w: &mut World, _: &Input, _: &()) {
        w.with_scratch::<Buffer, _>(|_, b| b.0.push(1));
    }
}
fn start() -> Sim {
    Sim::new::<Example>((), 1, Identity::default()).unwrap()
}
#[test]
fn edits_and_rebuilds_start_clear_after_steps_loads_and_restores() {
    let mut worlds = Vec::new();
    for boundary in 0..3 {
        let mut s = start();
        s.hold_confirmation();
        s.step(1);
        let checkpoint = s.checkpoint();
        match boundary {
            1 => s = Sim::load::<Example>(&s.save()).unwrap(),
            2 => s.restore(&checkpoint).unwrap(),
            _ => (),
        }
        for _ in 0..2 {
            s.edit(|w| {
                w.with_scratch::<Buffer, _>(|w, b| {
                    assert!(b.0.is_empty(), "edit reads prior scratch");
                    w.resource_mut::<Total>().0 = b.0.len() as u64;
                    b.0.push(2);
                })
            });
            assert_eq!(s.world().resource::<Total>().0, 0);
            s.rebuild_derived();
            assert!(s.world().query::<&Cache>().iter().all(|(_, c)| c.0 == 0));
        }
        worlds.push(s.save());
    }
    assert!(worlds.windows(2).all(|pair| pair[0] == pair[1]));
}
#[derive(Default)]
struct Panics {
    values: Vec<u8>,
    panic_clear: bool,
}
impl Scratch for Panics {
    fn clear(&mut self) {
        self.values.clear();
        assert!(!std::mem::take(&mut self.panic_clear), "clear seed");
    }
}
#[test]
fn caught_callback_and_clear_panics_return_the_slot_and_retry_clearing() {
    for in_clear in [false, true] {
        let mut s = start();
        s.edit(|w| {
            if in_clear {
                w.with_scratch::<Panics, _>(|_, p| p.panic_clear = true);
            }
        });
        s.edit(|w| {
            let panic = catch_unwind(AssertUnwindSafe(|| {
                w.with_scratch::<Panics, _>(|_, p| {
                    p.values.push(1);
                    panic!("callback seed");
                });
            }))
            .unwrap_err();
            let text = panic.downcast_ref::<&str>().copied().unwrap_or("");
            assert_eq!(
                text,
                if in_clear {
                    "clear seed"
                } else {
                    "callback seed"
                }
            );
            w.with_scratch::<Panics, _>(|_, p| assert!(p.values.is_empty()));
        });
        s.step(1);
    }
}
#[test]
fn escaping_scratch_panic_poisons_the_simulation() {
    let mut s = start();
    assert!(catch_unwind(AssertUnwindSafe(|| s.edit(|w| {
        w.with_scratch::<Buffer, _>(|_, _| panic!("escaping seed"));
    })))
    .is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| s.step(1))).is_err());
}
