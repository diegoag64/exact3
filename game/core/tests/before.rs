//! A clock predicate wakes only when its answer changes (LLP 1183.008.004 G6).
use exact_game_core::*;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Wait {
    first: Tick,
    second: Tick,
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seen(bool, bool);
components! { saved: [Wait], looks: [Seen], }
struct Waiting;
impl Game for Waiting {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, n: &u32) {
        for i in 0..*n {
            w.spawn(Wait {
                first: Tick(2 + u64::from(i)),
                second: Tick(200),
            });
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Wait>(w, |_, wait, out| {
            out.look(Seen(w.before(wait.first), w.before(wait.second)));
        });
    }
}
fn start(n: u32) -> Sim {
    Sim::new::<Waiting>(n, 1, Identity::default()).unwrap()
}
fn seen(sim: &Sim) -> Vec<(Entity, Seen)> {
    sim.world()
        .query::<&Wait>()
        .iter()
        .map(|(e, _)| (e, *sim.looks().get::<Seen>(e).unwrap()))
        .collect()
}
fn correct(sim: &Sim) -> bool {
    sim.world().query::<&Wait>().iter().all(|(e, w)| {
        sim.looks().get::<Seen>(e) == Some(&Seen(sim.tick() < w.first, sim.tick() < w.second))
    })
}
#[test]
fn future_past_and_multiple_thresholds_follow_the_clock() {
    let mut sim = start(2);
    let s = Settings::default();
    assert_eq!(sim.present(&s).scopes_rerun, 2);
    sim.step(1);
    assert_eq!(sim.present(&s).scopes_rerun, 0);
    sim.step(1);
    assert_eq!(sim.present(&s).scopes_rerun, 1);
    assert!(correct(&sim));
    assert_eq!(sim.present(&s).scopes_rerun, 0);
    sim.step(198);
    assert_eq!(sim.present(&s).scopes_rerun, 2);
    assert!(correct(&sim));
    sim.step(1);
    assert_eq!(sim.present(&s).scopes_rerun, 0);
}
#[test]
fn another_change_replaces_the_wake_and_departure_forgets_it() {
    let mut sim = start(2);
    let s = Settings::default();
    sim.present(&s);
    sim.edit(|w| {
        let entities: Vec<_> = w.query::<&Wait>().iter().map(|(e, _)| e).collect();
        w.require_mut::<Wait>(entities[0]).first = Tick(100);
        w.despawn(entities[1]);
    });
    sim.present(&s);
    sim.step(3);
    assert_eq!(sim.present(&s).scopes_rerun, 0);
    sim.step(97);
    assert_eq!(sim.present(&s).scopes_rerun, 1);
    assert!(correct(&sim));
}
#[test]
fn checkpoint_restore_and_save_load_rebuild_the_wakes() {
    let mut sim = start(2);
    sim.hold_confirmation();
    let s = Settings::default();
    sim.present(&s);
    let checkpoint = sim.checkpoint();
    let save = sim.save();
    sim.step(2);
    sim.present(&s);
    let expected = seen(&sim);
    sim.restore(&checkpoint).unwrap();
    sim.present(&s);
    assert!(correct(&sim));
    sim.step(2);
    sim.present(&s);
    assert_eq!(seen(&sim), expected);
    let mut loaded = Sim::load::<Waiting>(&save).unwrap();
    loaded.present(&s);
    loaded.step(2);
    loaded.present(&s);
    assert_eq!(seen(&loaded), expected);
}
#[cfg(debug_assertions)]
fn work(n: u32, seed: u8) -> bool {
    let mut sim = start(n);
    let s = Settings::default();
    sim.present(&s);
    if seed == 1 {
        sim.inject(Fault::RerunEveryScope);
    } else if seed == 2 {
        sim.inject_present(PresentFault::ScanResourceUsers);
    }
    sim.step(1);
    sim.reset_counters();
    let report = sim.present(&s);
    let work = sim.present_work();
    println!("N={n} seed={seed} waiting: {report:?} {work:?}");
    report.scopes_rerun == 0 && work.visited + work.user_steps + work.full_slots <= 64
}
#[cfg(debug_assertions)]
#[test]
fn waiting_work_is_bounded_at_eightfold_sizes_and_a_walk_is_refused() {
    for n in [128, 1024] {
        assert!(work(n, 0));
        assert!(!work(n, 1));
        assert!(!work(n, 2));
    }
}
#[cfg(debug_assertions)]
#[test]
fn seeded_missing_wake_is_refused_by_the_recorded_answer() {
    let mut sim = start(2);
    sim.inject_present(PresentFault::MissTick);
    sim.present(&Settings::default());
    sim.step(2);
    sim.present(&Settings::default());
    assert!(!correct(&sim), "the missed wake was not refused");
}
