//! Removed rows and dead runs retain their remaining values across destructor failures.
use super::*;
use std::rc::{Rc, Weak};

#[derive(Clone, Debug)]
struct Retired(Allocated, u32);
impl PartialEq for Retired {
    fn eq(&self, other: &Self) -> bool {
        self.1 == other.1
    }
}
components! { looks: [Retired], }
struct Scene<const N: u32>;
impl<const N: u32> Game for Scene<N> {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(super::list()).list(list())
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn(Value(0));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Value>(w, |_, v, out| {
            if v.0 == 2 {
                return;
            }
            for key in 0..N {
                out.instance(&key).look(Retired(
                    Allocated {
                        allocation: Rc::new(()),
                        trace: Rc::new(CleanupTrace::default()),
                        copy: 0,
                    },
                    v.0,
                ));
            }
            assert_ne!(v.0, 3, "interrupt staging before publication");
        });
    }
}
fn observe(value: &Retired) -> (Weak<()>, Rc<CleanupTrace>) {
    (Rc::downgrade(&value.0.allocation), value.0.trace.clone())
}
fn retirement<const N: u32>(dead: bool, seed: bool) {
    let mut sim = Sim::new::<Scene<N>>((), 0, Identity::default()).unwrap();
    #[cfg(debug_assertions)]
    if seed {
        sim.seed_present(PresentSeed::BulkRetirement);
    }
    let _ = seed;
    let present = |s: &mut Sim| s.present(&Settings::default());
    present(&mut sim);
    let mut observed: Vec<_> = sim
        .looks()
        .instances::<Retired>()
        .map(|(_, v)| observe(v))
        .collect();
    sim.edit(|w| w.require_mut::<Value>(entity(0)).0 = if dead { 3 } else { 1 });
    if dead {
        assert!(catch_unwind(AssertUnwindSafe(|| present(&mut sim))).is_err());
        observed.extend(
            sim.scopes.staging[0]
                .rows
                .iter()
                .map(|(_, value, _)| observe(value.as_any().downcast_ref::<Retired>().unwrap())),
        );
    } else {
        present(&mut sim);
        observed.extend(sim.looks().instances::<Retired>().map(|(_, v)| observe(v)));
    }
    for (_, trace) in observed.iter().skip(if dead { N as usize } else { 0 }) {
        trace.panic.set(true);
    }
    sim.edit(|w| {
        if dead {
            w.despawn(entity(0));
        } else {
            w.require_mut::<Value>(entity(0)).0 = 2;
        }
    });
    let panics = if dead { N } else { 2 * N };
    for attempt in 0..panics {
        assert!(
            catch_unwind(AssertUnwindSafe(|| present(&mut sim))).is_err(),
            "destructor {attempt}"
        );
        assert!(
            sim.scopes.pending_cleanup,
            "remaining retirement stays pending"
        );
        assert!(sim.looks().is_empty(), "removal is already published");
    }
    present(&mut sim);
    assert!(!sim.scopes.pending_cleanup);
    for (allocation, trace) in observed {
        assert_eq!(
            allocation.strong_count(),
            0,
            "every retired reference is released"
        );
        let mut dropped = trace.dropped.borrow().clone();
        dropped.sort_unstable();
        assert_eq!(
            dropped,
            (0..=trace.next.get()).collect::<Vec<_>>(),
            "each destructor runs once"
        );
    }
    println!(
        "retirement dead={dead}: {panics} caught panics, zero references, every copy dropped once"
    );
}
fn subprocess(dead: bool, seed: bool) {
    const CHILD: &str = "EXACT_RETIREMENT_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let seed = std::env::var_os("EXACT_RETIREMENT_SEED").is_some();
        retirement::<2>(dead, seed);
        retirement::<16>(dead, seed);
        return;
    }
    let name = if dead {
        "dead_staging_runs_retry_each_destructor"
    } else {
        "removed_looks_retry_each_destructor"
    };
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("present::machine_tests::retirement::{name}"),
            "--nocapture",
        ])
        .env(CHILD, "1")
        .envs(seed.then_some(("EXACT_RETIREMENT_SEED", "1")))
        .output()
        .unwrap();
    assert!(
        output.status.success() != seed,
        "retirement child {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    print!("{}", String::from_utf8_lossy(&output.stdout));
}
#[test]
fn removed_looks_retry_each_destructor() {
    subprocess(false, false);
}
#[test]
fn dead_staging_runs_retry_each_destructor() {
    subprocess(true, false);
}

#[cfg(debug_assertions)]
#[test]
fn seeded_bulk_retirement_is_refused() {
    subprocess(false, true);
    subprocess(true, true);
}
