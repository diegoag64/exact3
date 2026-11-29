//! Abandoned insertions and exhausted publication diagnostics use the real present path.
use super::*;

#[derive(Clone, Copy, Data)]
struct Phase(u32);
components! { saved: [Phase], }
struct ProbeScene;
impl Game for ProbeScene {
    type Args = ();
    fn registration() -> Registration {
        Registration::new().list(super::list()).list(list())
    }
    fn setup(w: &mut World, _: &()) {
        for _ in 0..3 {
            w.spawn(Phase(0));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
    fn present(_: &Read, _: &mut Present, _: &Settings) {}
}
fn fixture() -> Harness {
    Harness {
        sim: Sim::new::<ProbeScene>((), 1, Identity::default()).unwrap(),
        looks: Looks::default(),
        scopes: Scopes::default(),
    }
}
fn entity(index: u32) -> Entity {
    Entity {
        index,
        generation: 0,
    }
}
fn edit(s: &mut Harness, phases: &[(u32, u32)]) {
    s.sim.edit(|w| {
        for &(index, phase) in phases {
            w.get_mut::<Phase>(entity(index)).unwrap().0 = phase;
        }
    });
}
fn scene(w: &Read, p: &mut Present, control: &Rc<Control>) {
    p.each::<Phase>(w, |e, phase, out| {
        let _ = w.alive(entity(100 + phase.0));
        match e.index {
            0 if phase.0 != 0 => {
                out.look(Seen(10 + phase.0));
            }
            1 if phase.0 != 0 => {
                out.look(Seen(20 + phase.0));
            }
            2 => {
                if phase.0 == 1 {
                    out.instance(&0u32).look(Fragile {
                        value: 99,
                        copy: 0,
                        control: control.clone(),
                    });
                }
                out.look(Fragile {
                    value: 30 + phase.0,
                    copy: 0,
                    control: control.clone(),
                });
            }
            _ => {}
        }
    });
}
fn changes(looks: &Looks, since: u64) -> Vec<(Owner, u64, Change)> {
    looks
        .changes(since)
        .map(|c| (c.owner().clone(), c.look(), c.change()))
        .collect()
}
fn panic_text(panic: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = panic.downcast_ref::<String>() {
        s.clone()
    } else if let Some(s) = panic.downcast_ref::<&str>() {
        (*s).into()
    } else {
        panic!("expected a diagnostic string");
    }
}
fn abandoned_insertion(seed: bool) {
    let mut s = fixture();
    let control = Rc::new(Control::default());
    if seed {
        s.scopes.inject(PresentFault::PublicationSerialBirth);
    }
    drive(&mut s, |w, p, _| scene(w, p, &control));
    edit(&mut s, &[(0, 1), (2, 1)]);
    s.sim.edit(|w| w.teleport(entity(0)));
    let before = s.looks.clone();
    let deps = dependencies(&s.scopes);
    let pending = s.sim.world.breaks.borrow().clone();
    let committed = (s.scopes.settings, s.scopes.tick, s.scopes.reset);
    control.clone.set(1);
    let abort = catch_unwind(AssertUnwindSafe(|| {
        drive(&mut s, |w, p, _| scene(w, p, &control))
    }));
    assert!(panic_text(abort.unwrap_err()).contains("clone failure"));
    assert!(s.scopes.staging.iter().any(|run| run
        .rows
        .iter()
        .any(|(key, _, hint)| key == &(Owner::Entity(entity(0)), Seen::ID) && hint.born != 0)));
    assert!(
        observable(&s.looks, &before),
        "abort changed renderer observables"
    );
    assert!(
        dependencies(&s.scopes) == deps,
        "abort changed dependencies"
    );
    assert_eq!(*s.sim.world.breaks.borrow(), pending);
    assert_eq!(
        (s.scopes.settings, s.scopes.tick, s.scopes.reset),
        committed
    );
    assert!(s.scopes.unfinished);

    edit(&mut s, &[(0, 0), (1, 2), (2, 2)]);
    let serial = s.looks.serial();
    drive(&mut s, |w, p, _| scene(w, p, &control));
    assert_eq!(s.looks.get::<Seen>(entity(0)), None);
    assert_eq!(s.looks.get::<Seen>(entity(1)), Some(&Seen(22)));
    assert_eq!(
        changes(&s.looks, serial),
        [
            (Owner::Entity(entity(1)), Seen::ID, Change::Added),
            (Owner::Entity(entity(2)), Fragile::ID, Change::Changed),
        ]
    );

    edit(&mut s, &[(0, 3)]);
    let serial = s.looks.serial();
    drive(&mut s, |w, p, _| scene(w, p, &control));
    assert_eq!(s.looks.get::<Seen>(entity(0)), Some(&Seen(13)));
    assert_eq!(s.looks.get::<Seen>(entity(1)), Some(&Seen(22)));
    assert_eq!(s.looks.len(), 3);
    assert_eq!(
        changes(&s.looks, serial),
        [(Owner::Entity(entity(0)), Seen::ID, Change::Added),]
    );
    assert_eq!(s.looks.before::<Seen>(entity(0)), None);
    assert_eq!(s.looks.before::<Seen>(entity(1)), None);
}
#[test]
fn an_abandoned_insertion_cannot_claim_a_published_rows_slot() {
    abandoned_insertion(false);
}
#[test]
fn seeded_publication_serial_birth_is_refused() {
    let refusal =
        panic_text(catch_unwind(AssertUnwindSafe(|| abandoned_insertion(true))).unwrap_err());
    assert!(refusal.contains("declare it in one scope"), "{refusal}");
    println!("REFUSED PublicationSerialBirth: {refusal}");
}

const COUNTERS: [PresentFault; 4] = [
    PresentFault::CheckedCounters,
    PresentFault::CheckedLookups,
    PresentFault::CheckedPageProbes,
    PresentFault::CheckedRowProbes,
];
fn counter(work: &mut PresentWork, fault: PresentFault) -> &mut u64 {
    match fault {
        PresentFault::CheckedCounters => &mut work.scope_slots,
        PresentFault::CheckedLookups => &mut work.lookups,
        PresentFault::CheckedPageProbes => &mut work.page_probes,
        PresentFault::CheckedRowProbes => &mut work.row_probes,
        _ => panic!("expected a publication counter"),
    }
}
fn exhausted_incremental(fault: PresentFault, seed: bool) {
    let (mut s, mut clean) = (fixture(), fixture());
    let control = Rc::new(Control::default());
    for s in [&mut s, &mut clean] {
        edit(s, &[(0, 1), (1, 2)]);
        drive(s, |w, p, _| scene(w, p, &control));
        edit(s, &[(0, 3)]);
        s.scopes.reset();
    }
    drive(&mut clean, |w, p, _| scene(w, p, &control));
    let mut delta = clean.scopes.work();
    assert!(delta.page_probes > 0 && delta.row_probes > 0);
    for fault in COUNTERS {
        assert!(
            *counter(&mut delta, fault) > 0,
            "{fault:?} needs a positive delta"
        );
    }
    println!(
        "incremental {fault:?} seed={seed}: scope_slots={} lookups={} page_probes={} row_probes={}",
        delta.scope_slots, delta.lookups, delta.page_probes, delta.row_probes
    );
    let mut work = s.scopes.work();
    *counter(&mut work, fault) = u64::MAX;
    s.scopes.work.set(work);
    if seed {
        s.scopes.inject(fault);
    }
    let probes = s.sim.world.store.work().counters();
    drive(&mut s, |w, p, _| scene(w, p, &control));
    let after = s.sim.world.store.work().counters();
    assert_eq!(
        after.mark_pages_probed() - probes.mark_pages_probed(),
        delta.page_probes
    );
    assert_eq!(
        after.row_marks_probed() - probes.row_marks_probed(),
        delta.row_probes
    );
    *counter(&mut delta, fault) = u64::MAX;
    assert_eq!(s.scopes.work(), delta);
    assert!(!s.scopes.unfinished);
    assert!(observable(&s.looks, &clean.looks));
    assert!(dependencies(&s.scopes) == dependencies(&clean.scopes));
    assert_eq!(s.looks.get::<Seen>(entity(0)), Some(&Seen(13)));
    assert_eq!(s.looks.get::<Seen>(entity(1)), Some(&Seen(22)));
    assert_eq!(s.looks.before::<Seen>(entity(0)), Some(&Seen(11)));
    assert_eq!(
        changes(&s.looks, s.looks.serial() - 1),
        [(Owner::Entity(entity(0)), Seen::ID, Change::Changed),]
    );
}
#[test]
fn every_publication_counter_saturates_on_an_incremental_present() {
    for fault in COUNTERS {
        exhausted_incremental(fault, false);
    }
}
#[test]
fn seeded_checked_publication_counters_are_refused() {
    for fault in COUNTERS {
        let refusal = panic_text(
            catch_unwind(AssertUnwindSafe(|| exhausted_incremental(fault, true))).unwrap_err(),
        );
        assert!(
            refusal.contains("attempt to add with overflow"),
            "{refusal}"
        );
        println!("REFUSED {fault:?}: {refusal}");
    }
}
