use super::*;
use crate::*;
#[derive(Clone, Copy, Default, Data)]
struct Value(u32);
#[derive(Clone, Debug, PartialEq)]
struct Seen(bool);
components! { resources: [Value], looks: [Seen], }
struct Reset;
impl Game for Reset {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, _: &()) {
        w.insert_resource(Value(0));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.global(|out| {
            out.instance("reset")
                .look(Seen(w.epochs_start_over(crate::Revision(0))));
        });
    }
}
fn reset(seed: bool) -> u64 {
    let mut sim = Sim::new::<Reset>((), 1, Identity::default()).unwrap();
    sim.present(&Settings::default());
    #[cfg(debug_assertions)]
    if seed {
        sim.inject_present(PresentFault::MissReset);
    }
    let _ = seed;
    // No world mark moves: only the start-over revision changes.
    sim.epochs
        .start_over(sim.world.store.revision(), &sim.world.hier);
    sim.present(&Settings::default()).scopes_rerun
}
#[test]
fn reset_readers_run_without_the_stale_flag() {
    assert_eq!(reset(false), 1);
}
#[cfg(debug_assertions)]
#[test]
fn seeded_ignored_reset_is_refused() {
    assert_ne!(reset(true), 1);
}
