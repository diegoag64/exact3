//! Lifecycle-read acceptance (LLP 1183.000 F1).

use crate::*;

#[derive(Clone, Copy, Debug, PartialEq, Data)]
struct Watches(Entity);
#[derive(Clone, Copy, Debug, PartialEq)]
struct Visible(bool);
components! { saved: [Watches], looks: [Visible], }

struct Field;
impl Game for Field {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new().list(list())
    }
    fn setup(w: &mut World, n: &u32) {
        for _ in 0..*n {
            let target = w.spawn(());
            w.spawn(Watches(target));
        }
    }
    fn tick(_: &mut World, _: &Input, _: &u32) {}
    fn present(w: &Read, p: &mut Present, _: &Settings) {
        p.each::<Watches>(w, |_, watches, out| {
            out.look(Visible(w.alive(watches.0)));
        });
    }
}

/// The bound is ten reruns for ten deaths, independent of the number of readers.
/// Each expected value comes from the read handle's current answer.
fn lifecycle_reads(n: u32) -> Result<(), String> {
    let mut sim = Sim::new::<Field>(n, 1, Identity::default()).unwrap();
    let settings = Settings::default();
    sim.present(&settings);
    let watchers: Vec<_> = sim
        .world()
        .query::<&Watches>()
        .iter()
        .step_by(n as usize / 10)
        .map(|(e, w)| (e, w.0))
        .collect();
    assert_eq!(watchers.len(), 10);
    let since = sim.world().revision();
    let epochs: Vec<_> = watchers
        .iter()
        .map(|(_, target)| sim.world().pose_epoch(*target))
        .collect();
    assert!(epochs.iter().all(|epoch| *epoch > 0));
    sim.edit(|w| {
        for (_, target) in &watchers {
            assert!(w.despawn(*target));
        }
    });
    let read = sim.world();
    let component_marks = read
        .world
        .store
        .columns()
        .iter()
        .map(|column| column.marked(since.0).count())
        .sum::<usize>();
    assert_eq!(component_marks, 0, "a component mark would expose a death");
    assert!(watchers.iter().all(|(_, target)| !read.alive(*target)));
    assert!(watchers
        .iter()
        .all(|(_, target)| read.pose_epoch(*target) == 0));
    assert_eq!(read.len(), (2 * n - 10) as usize);
    assert!(read.revision() > since);
    assert!(!read.epochs_start_over(since));
    sim.reset_counters();
    let report = sim.present(&settings);
    assert!(
        sim.looks().breaks().is_empty(),
        "a pose break would expose a death"
    );
    let correct = watchers.iter().all(|(watcher, target)| {
        sim.looks().get::<Visible>(*watcher) == Some(&Visible(sim.world().alive(*target)))
    });
    println!(
        "N={n}, deaths=10, component_marks={component_marks}, breaks=0, reruns={}, correct={correct}",
        report.scopes_rerun
    );
    if correct && report.scopes_rerun == 10 {
        return Ok(());
    }
    let proof = sim
        .present_all(&settings)
        .expect_err("proof must find the stale read");
    assert_eq!(proof.look, "Visible");
    assert_eq!(proof.owner, Owner::Entity(watchers[0].0));
    Err(format!(
        "N={n}: lifecycle read left {:?} stale: {proof}",
        proof.owner
    ))
}

#[test]
fn lifecycle_read_law_holds_at_both_sizes() {
    for n in [8_000, 64_000] {
        lifecycle_reads(n).unwrap();
    }
}
