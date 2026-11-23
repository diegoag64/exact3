//! A simulation is poisoned when a panic unwinds out of a call that was changing
//! what it saves, and when its store is. Each sequence here ends with the
//! simulation refusing every call that reads or changes the world, by naming the
//! cause, and with a checkpoint taken beforehand opening to the hash it had. A
//! panic in `present` or `view` poisons nothing. These run under Miri
//! (`scripts/miri`), which is told to allow what a poisoned store leaks.

use exact_game_core::*;
use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};

thread_local! {
    /// The next drop of a `Fragile` panics, and the next clone of one.
    static PANIC_ON_DROP: Cell<bool> = const { Cell::new(false) };
    static PANIC_ON_CLONE: Cell<bool> = const { Cell::new(false) };
    /// The function of the game that panics when it is next called.
    static PANIC_IN: Cell<&'static str> = const { Cell::new("") };
    /// The looks `view` declares, in this order, and whether the next comparison
    /// of a `Touchy` panics.
    static VIEW_LOOKS: Cell<&'static [&'static str]> = const { Cell::new(&[]) };
    static PANIC_ON_COMPARE: Cell<bool> = const { Cell::new(false) };
    /// The level of each `Dial` dropped, in order, and the level whose next drop
    /// panics.
    static DROPPED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    static PANIC_ON_DROP_OF: Cell<Option<u32>> = const { Cell::new(None) };
}

mod brittle {
    use super::*;

    #[derive(Clone, Copy, Data)]
    pub struct Anchor(pub u32);

    /// A row that owns an allocation, and whose drop and clone panic when told to.
    pub struct Fragile(pub String);

    impl Clone for Fragile {
        fn clone(&self) -> Fragile {
            assert!(!PANIC_ON_CLONE.replace(false), "a clone panics");
            Fragile(self.0.clone())
        }
    }

    impl Drop for Fragile {
        fn drop(&mut self) {
            assert!(!PANIC_ON_DROP.replace(false), "a drop panics");
        }
    }

    impl Rebuild for Fragile {
        const READS: &'static [u64] = &[Anchor::ID];
        fn rebuild(_: &mut World, _: Cleared<'_>) {}
    }

    #[derive(Clone, Debug, PartialEq)]
    pub struct Shown(pub u32);

    /// A look of a view, and one whose comparison panics when told to.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Steady(pub u32);

    #[derive(Clone, Debug)]
    pub struct Touchy(pub u32);

    impl PartialEq for Touchy {
        fn eq(&self, other: &Touchy) -> bool {
            assert!(!PANIC_ON_COMPARE.replace(false), "a comparison panics");
            self.0 == other.0
        }
    }

    components! {
        saved: [Anchor],
        derived: [Fragile],
        looks: [Shown, Steady, Touchy],
    }

    /// A count kept outside the world's pages, whose restore panics when told to.
    #[derive(Default)]
    pub struct Tally(pub u64);

    impl Capability for Tally {
        fn name(&self) -> &'static str {
            "tally"
        }
        fn checkpoint(&self) -> Box<dyn std::any::Any> {
            Box::new(self.0)
        }
        fn restore(&mut self, checkpoint: &dyn std::any::Any) {
            assert!(PANIC_IN.get() != "capability", "a capability panics");
            self.0 = *checkpoint.downcast_ref().expect("a tally's checkpoint");
        }
        fn save(&self, w: &mut data::Writer) {
            w.u64(self.0);
        }
        fn load(&mut self, r: &mut data::Reader) -> Result<(), data::DecodeError> {
            self.0 = r.u64()?;
            Ok(())
        }
        fn checkpoint_cost(&self) -> Cost {
            Cost::Bytes(8)
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
            self
        }
    }

    /// Five entities in one page of 64 rows. A tick writes the first two anchors,
    /// then counts; `present` shows each anchor; `view` puts a camera at the tick.
    pub struct Brittle;

    impl Game for Brittle {
        type Args = ();
        fn registration() -> Registration {
            let tally = |_| Box::new(Tally::default()) as Box<dyn Capability>;
            Registration::new()
                .list(list())
                .page_rows(64)
                .capability(None, tally)
        }
        fn setup(w: &mut World, _: &()) {
            for i in 0..5 {
                w.spawn((Anchor(i), Fragile(format!("fragile {i}"))));
            }
        }
        fn tick(w: &mut World, _: &Input, _: &()) {
            w.query::<&mut Anchor>()
                .for_each_entity(|entity, mut anchor| {
                    if entity.index < 2 {
                        anchor.0 += 1;
                    }
                });
            assert!(PANIC_IN.get() != "tick", "a tick panics");
            w.capability_mut::<Tally>().0 += 1;
        }
        fn present(w: &Read, p: &mut Present, _: &Settings) {
            p.each::<Anchor>(w, |entity, anchor, out| {
                let panics = PANIC_IN.get() == "present" && entity.index == 1;
                assert!(!panics, "a present panics");
                out.look(Shown(anchor.0));
            });
        }
        fn view(w: &Read, v: &mut ViewTick) {
            assert!(PANIC_IN.get() != "view", "a view panics");
            let translation = math::Vec3::new(w.tick().0 as f32, 0.0, 0.0);
            let pose = math::Pose {
                translation,
                ..math::Pose::IDENTITY
            };
            v.camera(Camera::new(pose, Lens::orthographic(10.0)));
            for look in VIEW_LOOKS.get() {
                match *look {
                    "steady" => drop(v.instance("steady").look(Steady(1))),
                    _ => drop(v.instance("touchy").look(Touchy(1))),
                }
            }
        }
    }
}
use brittle::{Anchor, Brittle, Fragile, Shown};

fn said(panic: Box<dyn std::any::Any + Send>) -> String {
    let text = panic.downcast_ref::<String>().cloned();
    text.or(panic.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

/// What a call that must panic said.
fn panics(call: impl FnOnce()) -> Result<String, String> {
    let panicked = catch_unwind(AssertUnwindSafe(call));
    panicked.err().map(said).ok_or("nothing panicked".into())
}

/// A simulation `ticks` ticks in, holding its confirmation, with its entities.
fn started(ticks: u64) -> (Sim, Vec<Entity>) {
    PANIC_IN.set("");
    let mut sim = Sim::new::<Brittle>((), 1, Identity::default()).unwrap();
    sim.hold_confirmation();
    sim.step(ticks);
    let mut entities = Vec::new();
    sim.world()
        .query::<&Anchor>()
        .for_each_entity(|entity, _| entities.push(entity));
    (sim, entities)
}

/// A call by its name.
type Named = (&'static str, fn(&mut Sim, &Checkpoint));

/// Every call that reads or changes what a simulation saves.
const CALLS: &[Named] = &[
    ("step", |sim, _| sim.step(1)),
    ("advance", |sim, _| {
        sim.advance(1, &Settings::default());
    }),
    ("save", |sim, _| {
        sim.save();
    }),
    ("hash", |sim, _| {
        sim.hash();
    }),
    ("checkpoint", |sim, _| {
        sim.checkpoint();
    }),
    ("restore", |sim, checkpoint| {
        let _ = sim.restore(checkpoint);
    }),
    ("deliver", |sim, _| {
        let _ = sim.deliver(&mut Delivery::new(sim.lifetime()), Policy::Live);
    }),
    ("edit", |sim, _| sim.edit(|_| ())),
    ("fork", |sim, _| {
        let _ = sim.fork(ForkBudget { ticks: 1, bytes: 8 });
    }),
    ("present", |sim, _| {
        sim.present(&Settings::default());
    }),
    ("view", |sim, _| {
        sim.view(&mut View::default(), &Settings::default());
    }),
    ("world", |sim, _| {
        sim.world();
    }),
];

/// A poisoned simulation refuses each call, naming the `cause`.
fn refuses(sim: &mut Sim, checkpoint: &Checkpoint, cause: &str) -> Result<(), String> {
    for (name, call) in CALLS {
        let refused = panics(|| call(&mut *sim, checkpoint));
        let why = refused.map_err(|_| format!("`{name}` was not refused"))?;
        if !(why.contains("the simulation is poisoned") && why.contains(cause)) {
            return Err(format!(
                "`{name}` was refused without naming {cause}: {why}"
            ));
        }
    }
    Ok(())
}

/// What every sequence ends with: the simulation refuses, and the checkpoint
/// taken before opens to the hash it had, in a simulation that goes on as one
/// that never met the panic does.
fn ends(mut sim: Sim, checkpoint: Checkpoint, before: u64, cause: &str) -> Result<(), String> {
    refuses(&mut sim, &checkpoint, cause)?;
    drop(sim);
    let mut opened = checkpoint.open();
    if (opened.hash(), opened.hash_uncached()) != (before, before) {
        return Err("the checkpoint taken before does not open to the hash it had".into());
    }
    let (mut twin, _) = started(checkpoint.tick().0);
    opened.step(2);
    twin.step(2);
    opened.present(&Settings::default());
    match opened.hash() == twin.hash() {
        true => Ok(()),
        false => Err("the simulation opened over the checkpoint does not go on".into()),
    }
}

/// A panic out of `tick`, after the tick's writes. `seeded`: the simulation
/// forgets that it is poisoned.
fn a_tick_that_panics(seeded: bool) -> Result<(), String> {
    let (mut sim, _) = started(2);
    let (checkpoint, before) = (sim.checkpoint(), sim.hash());
    #[cfg(debug_assertions)]
    if seeded {
        // SAFETY: the panic below is the game's own, between two of its writes:
        // the store is whole, and is not poisoned.
        unsafe { sim.inject_unsound(Fault::ForgetPoison) };
    }
    let _ = seeded;
    PANIC_IN.set("tick");
    panics(|| sim.step(1))?;
    PANIC_IN.set("");
    // The tick wrote its rows and did not count: the simulation is between two.
    if seeded {
        return refuses(&mut sim, &checkpoint, "a panic unwound out of `tick`");
    }
    ends(sim, checkpoint, before, "a panic unwound out of `tick`")
}

#[test]
fn a_panic_out_of_a_tick_poisons_the_simulation() {
    a_tick_that_panics(false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_simulation_that_forgets_it_is_poisoned_is_refused() {
    let refused = a_tick_that_panics(true).unwrap_err();
    assert!(refused.contains("`step` was not refused"), "{refused}");
}

#[test]
fn a_panic_out_of_an_edit_or_a_capability_s_restore_poisons_the_simulation() {
    let (mut sim, entities) = started(2);
    let (checkpoint, before) = (sim.checkpoint(), sim.hash());
    let edited = panics(|| {
        sim.edit(|w| {
            w.require_mut::<Anchor>(entities[0]).0 = 99;
            panic!("an edit panics");
        })
    });
    edited.unwrap();
    ends(sim, checkpoint, before, "a panic unwound out of `edit`").unwrap();

    let (mut sim, _) = started(2);
    let (checkpoint, before) = (sim.checkpoint(), sim.hash());
    sim.step(1);
    PANIC_IN.set("capability");
    panics(|| drop(sim.restore(&checkpoint))).unwrap();
    PANIC_IN.set("");
    ends(sim, checkpoint, before, "a panic unwound out of `restore`").unwrap();
}

/// A restore, one tick after its checkpoint, that a row's `Drop` interrupts as
/// the pages it replaced are released: the simulation's own state is the
/// checkpoint's by then.
fn a_restore_interrupted_by_a_drop(fault: Option<Fault>) -> Result<(), String> {
    let (mut sim, entities) = started(2);
    let (checkpoint, before) = (sim.checkpoint(), sim.hash());
    #[cfg(debug_assertions)]
    fault.into_iter().for_each(|fault| sim.inject(fault));
    let _ = fault;
    sim.step(1);
    // The write makes the page of `Fragile` the store's alone, so the restore
    // drops its rows.
    sim.edit(|w| w.require_mut::<Fragile>(entities[0]).0.push('!'));
    PANIC_ON_DROP.set(true);
    panics(|| drop(sim.restore(&checkpoint)))?;
    if sim.tick() != checkpoint.tick() {
        return Err(format!(
            "the rows are the checkpoint's and the tick is {}, not {}",
            sim.tick().0,
            checkpoint.tick().0
        ));
    }
    ends(
        sim,
        checkpoint,
        before,
        "restoring over `Fragile` did not finish",
    )
}

#[test]
fn a_restore_that_a_drop_interrupts_has_installed_the_checkpoint_s_tick_and_poisons() {
    a_restore_interrupted_by_a_drop(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_restore_that_releases_pages_before_it_installs_its_state_is_refused() {
    let refused = a_restore_interrupted_by_a_drop(Some(Fault::ReleaseBeforeState)).unwrap_err();
    assert!(refused.contains("and the tick is 3, not 2"), "{refused}");
}

#[test]
fn a_component_that_panics_in_a_despawn_or_a_page_copy_poisons_the_simulation() {
    // A `Drop` that panics as its entity is despawned.
    let (mut sim, entities) = started(2);
    let (checkpoint, before) = (sim.checkpoint(), sim.hash());
    PANIC_ON_DROP.set(true);
    let despawned = panics(|| {
        sim.edit(|w| w.despawn(entities[2]));
    });
    despawned.unwrap();
    let cause = "removing a row of `Fragile` did not finish";
    ends(sim, checkpoint, before, cause).unwrap();

    // A `Clone` that panics as a write copies a page the checkpoint shares.
    let (mut sim, entities) = started(2);
    let (checkpoint, before) = (sim.checkpoint(), sim.hash());
    PANIC_ON_CLONE.set(true);
    panics(|| sim.edit(|w| w.require_mut::<Fragile>(entities[1]).0.push('!'))).unwrap();
    let cause = "copying a page of `Fragile` did not finish";
    ends(sim, checkpoint, before, cause).unwrap();
}

/// A present that panics part-way, then a tick, then a present: nothing is
/// poisoned, the look store starts over, and every scope runs.
fn a_present_that_panics(fault: Option<Fault>) -> Result<(), String> {
    let (mut sim, entities) = started(2);
    let (mut twin, _) = started(2);
    #[cfg(debug_assertions)]
    fault.into_iter().for_each(|fault| sim.inject(fault));
    let _ = fault;
    let settings = Settings::default();
    sim.present(&settings);
    twin.present(&settings);
    let read = sim.looks().serial();
    sim.step(1);
    twin.step(1);
    PANIC_IN.set("present");
    panics(|| {
        sim.present(&settings);
    })?;
    PANIC_IN.set("");
    sim.step(1);
    twin.step(1);
    if sim.hash() != twin.hash() || sim.save() != twin.save() {
        return Err("a present that panicked changed what is saved".into());
    }
    // The scope of the first entity had run when the second's panicked.
    let report = sim.present(&settings);
    twin.present(&settings);
    if report.scopes_rerun != entities.len() as u64 {
        return Err(format!(
            "the present after one that panicked ran {} scopes of {}",
            report.scopes_rerun,
            entities.len()
        ));
    }
    let looks = |sim: &Sim| -> Vec<Option<Shown>> {
        let look = |entity: &Entity| sim.looks().get::<Shown>(*entity).cloned();
        entities.iter().map(look).collect()
    };
    match sim.looks().serial() == read + 1 && looks(&sim) == looks(&twin) {
        true => Ok(()),
        false => Err("the whole retry did not publish one complete present".into()),
    }
}

#[test]
fn a_panic_out_of_a_present_poisons_nothing_and_the_look_store_starts_over() {
    a_present_that_panics(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_present_that_keeps_the_looks_of_one_that_panicked_is_refused() {
    let refused = a_present_that_panics(Some(Fault::PresentKeepsLooks)).unwrap_err();
    assert!(refused.contains("ran 2 scopes of 5"), "{refused}");
}

#[test]
fn a_panic_out_of_a_view_poisons_nothing_and_leaves_the_view_as_it_was() {
    let (mut sim, _) = started(2);
    let mut view = View::default();
    sim.view(&mut view, &Settings::default());
    let camera = view.camera().map(|(camera, _)| *camera);
    sim.step(1);
    PANIC_IN.set("view");
    let viewed = panics(|| {
        sim.view(&mut view, &Settings::default());
    });
    viewed.unwrap();
    PANIC_IN.set("");
    assert_eq!(view.camera().map(|(camera, _)| *camera), camera);
    sim.step(1);
    sim.view(&mut view, &Settings::default());
    assert_ne!(view.camera().map(|(camera, _)| *camera), camera);
    assert_eq!(sim.hash(), sim.hash_uncached());
}

/// A view declares one look; the next declares a new look and then the first,
/// whose comparison panics once the new one is installed; the one after declares
/// neither, and a consumer of the overlay is told to start over.
fn a_view_whose_application_panics(fault: Option<Fault>) -> Result<(), String> {
    let (sim, _) = started(2);
    #[cfg(debug_assertions)]
    fault.into_iter().for_each(|fault| sim.inject(fault));
    let _ = fault;
    let mut view = View::default();
    VIEW_LOOKS.set(&["touchy"]);
    sim.view(&mut view, &Settings::default());
    VIEW_LOOKS.set(&["steady", "touchy"]);
    PANIC_ON_COMPARE.set(true);
    let applied = panics(|| {
        sim.view(&mut view, &Settings::default());
    });
    VIEW_LOOKS.set(&[]);
    applied?;
    let read = view.looks().serial();
    sim.view(&mut view, &Settings::default());
    if !view.looks().is_empty() {
        return Err(format!(
            "a view that declares no look holds {}",
            view.looks().len()
        ));
    }
    match view.looks().starts_over(read) && sim.hash() == sim.hash_uncached() {
        true => Ok(()),
        false => Err("the overlay did not start over, or the simulation is not whole".into()),
    }
}

#[test]
fn a_view_whose_application_a_panic_interrupts_starts_its_overlay_over() {
    a_view_whose_application_panics(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_view_that_keeps_the_overlay_of_an_interrupted_application_is_refused() {
    let refused = a_view_whose_application_panics(Some(Fault::ViewKeepsLooks)).unwrap_err();
    assert!(refused.contains("declares no look holds 1"), "{refused}");
}

mod dialed {
    use super::*;

    /// Arguments whose drop is recorded, and panics when told to.
    #[derive(Clone, Default)]
    pub struct Dial {
        pub level: u32,
    }

    impl Data for Dial {
        fn encode(&self, w: &mut data::Writer) {
            w.u32(self.level);
        }
        fn decode(r: &mut data::Reader) -> Result<Self, data::DecodeError> {
            r.u32().map(|level| Dial { level })
        }
        fn shape() -> data::Shape {
            data::Shape::U32
        }
    }

    impl Drop for Dial {
        fn drop(&mut self) {
            DROPPED.with_borrow_mut(|dropped| dropped.push(self.level));
            let panics = PANIC_ON_DROP_OF.get() == Some(self.level);
            PANIC_ON_DROP_OF.set(PANIC_ON_DROP_OF.get().filter(|_| !panics));
            assert!(!panics, "an argument panics as it is dropped");
        }
    }

    /// How many ticks have run.
    #[derive(Clone, Copy, Data)]
    pub struct Turns(pub u32);

    components! { resources: [Turns] }

    /// A tick counts in a resource.
    pub struct Dialed;

    impl Game for Dialed {
        type Args = Dial;
        fn registration() -> Registration {
            Registration::new().list(list())
        }
        fn setup(w: &mut World, _: &Dial) {
            w.insert_resource(Turns(0));
        }
        fn tick(w: &mut World, _: &Input, _: &Dial) {
            w.resource_mut::<Turns>().0 += 1;
        }
    }
}

/// A checkpoint under the arguments at level 1; a change to level 2, which a tick
/// admits; a change to level 9, still queued when the checkpoint is restored. The
/// drop of the arguments at `level` panics: the restore has installed everything
/// by then, and drops nothing after it.
fn a_restore_over_arguments_whose_drop_panics(
    level: u32,
    fault: Option<Fault>,
) -> Result<(), String> {
    use dialed::{Dial, Dialed};
    let dial = |level| Dial { level };
    let mut sim = Sim::new::<Dialed>(dial(1), 1, Identity::default()).map_err(|e| e.to_string())?;
    #[cfg(debug_assertions)]
    fault.into_iter().for_each(|fault| sim.inject(fault));
    let _ = fault;
    sim.hold_confirmation();
    sim.step(2);
    let (checkpoint, before) = (sim.checkpoint(), sim.hash());
    sim.set_args(dial(2));
    sim.step(1);
    sim.set_args(dial(9));
    DROPPED.take();
    PANIC_ON_DROP_OF.set(Some(level));
    panics(|| drop(sim.restore(&checkpoint)))?;
    let dropped = DROPPED.take();
    if sim.tick() != checkpoint.tick() {
        return Err(format!(
            "the tick is {}, not {}",
            sim.tick().0,
            checkpoint.tick().0
        ));
    }
    refuses(&mut sim, &checkpoint, "a panic unwound out of `restore`")?;
    #[cfg(debug_assertions)]
    {
        // SAFETY: the panic was an argument's, in no component's code and after
        // the store's tables were installed: the store is whole, and not poisoned.
        unsafe { sim.inject_unsound(Fault::ForgetPoison) };
        let held = first_difference(&sim.save(), &checkpoint.open().save());
        if let Some(found) = held.map_err(|e| e.to_string())? {
            let found = found.describe(&Dialed::registration());
            return Err(format!("what is held is not the checkpoint's: {found}"));
        }
    }
    // The arguments in use go before the queued ones, and nothing after a panic.
    let expected = &[2, 9][..if level == 2 { 1 } else { 2 }];
    if dropped != expected {
        return Err(format!(
            "the restore dropped the arguments at {dropped:?}, not {expected:?}"
        ));
    }
    match checkpoint.open().hash() == before {
        true => Ok(()),
        false => Err("the checkpoint taken before does not open to the hash it had".into()),
    }
}

#[test]
fn a_restore_has_installed_everything_when_a_queued_argument_s_drop_panics() {
    a_restore_over_arguments_whose_drop_panics(9, None).unwrap();
}

#[test]
fn a_restore_drops_nothing_after_an_outgoing_value_s_drop_panics() {
    a_restore_over_arguments_whose_drop_panics(2, None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_restore_that_drops_queued_arguments_before_it_installs_its_state_is_refused() {
    let seeded = a_restore_over_arguments_whose_drop_panics(9, Some(Fault::ReleaseBeforeState));
    let refused = seeded.unwrap_err();
    assert!(refused.contains("the tick is 3, not 2"), "{refused}");
}
