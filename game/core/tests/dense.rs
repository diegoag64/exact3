//! The dense form of a query in a game (LLP 1183.005 P1) and the pose step's
//! page copy: the same world as the ordinary traversal, the same change sets to
//! every reader, a panic, the order test, watches, and a page of world poses
//! copied whole only where every row reads as given. Each `seeded_` test injects
//! one failure and requires its check to refuse it.

#[path = "dense/twins.rs"]
mod twins;

use exact_game_core::math::{Pose, Quat, Vec3};
use exact_game_core::*;
use std::panic::{catch_unwind, AssertUnwindSafe};
use twins::{Count, Heat, Layout, Twins, LAST, LAYOUTS};

type Check = Result<(), String>;

/// Every tick's hash over every layout, at 600 ticks: the same natively and as
/// wasm (`cargo build --release -p exact-game-core --example dense_digest
/// --target wasm32-unknown-unknown`, its export `dense_digest(600)` under Bun).
const DIGEST: u64 = 0x0e47_decd_82bc_672e;

fn sims(layout: Layout) -> (Sim, Sim) {
    let make = |dense: bool| {
        let mut sim = match dense {
            false => Sim::new::<Twins<false>>(layout, 5, Identity::default()),
            true => Sim::new::<Twins<true>>(layout, 5, Identity::default()),
        }
        .unwrap();
        sim.hold_confirmation();
        sim
    };
    (make(false), make(true))
}

/// Injects a fault in a development build; a release build has none to inject.
fn inject(_sim: &Sim, _fault: Option<Fault>) {
    #[cfg(debug_assertions)]
    match _fault {
        // SAFETY: no checkpoint's page is read while a slice over it lives.
        Some(Fault::DenseLendShared) => unsafe { _sim.inject_unsound(Fault::DenseLendShared) },
        Some(fault) => _sim.inject(fault),
        None => {}
    }
}

// 1. The same world.

/// The check's ticks; a checkpoint every `EVERY`, all held; a save and load at
/// `SAVE`; and at `RESTORE` a restore of the checkpoint one `EVERY` before.
const TICKS: u32 = if cfg!(miri) { 8 } else { 600 };
const EVERY: u32 = if cfg!(miri) { 1 } else { 50 };
const SAVE: u32 = TICKS / 2;
const RESTORE: u32 = TICKS * 3 / 4;

/// `TICKS` ticks of each layout by both forms: equal hashes at every tick, and
/// after the restore each of the next `EVERY` ticks hashes as it did.
fn same_world(fault: Option<Fault>) -> Check {
    for layout in LAYOUTS {
        let (mut a, mut b) = sims(layout);
        inject(&b, fault);
        let (mut held, mut hashes, mut again) = (Vec::new(), Vec::new(), 0);
        let mut tick = 0;
        while tick < TICKS {
            if tick == RESTORE && again == 0 {
                let (at, ca, cb) = held.iter().rfind(|c: &&(u32, _, _)| c.0 < tick).unwrap();
                a.restore(ca).map_err(|e| e.to_string())?;
                b.restore(cb).map_err(|e| e.to_string())?;
                tick = *at;
            } else if tick % EVERY == 0 {
                held.push((tick, a.checkpoint(), b.checkpoint()));
            }
            if tick == SAVE {
                a = Sim::load::<Twins<false>>(&a.save()).map_err(|e| e.to_string())?;
                b = Sim::load::<Twins<true>>(&b.save()).map_err(|e| e.to_string())?;
                a.hold_confirmation();
                b.hold_confirmation();
                inject(&b, fault);
            }
            a.step(1);
            b.step(1);
            let (ha, hb) = (a.hash(), b.hash());
            if ha != hb {
                return Err(format!(
                    "{layout:?}: tick {tick} hashes {ha:#x} and {hb:#x}"
                ));
            }
            match hashes.get(tick as usize) {
                Some(h) if *h != ha => return Err(format!("tick {tick} again: {ha:#x}")),
                Some(_) => again += 1,
                None => hashes.push(ha),
            }
            tick += 1;
        }
        if again != EVERY {
            return Err(format!("{layout:?}: {again} hashes compared again"));
        }
        if a.save() != b.save() {
            return Err(format!("{layout:?}: the saves differ"));
        }
    }
    Ok(())
}

#[test]
fn both_forms_keep_the_same_world_through_checkpoints_saves_and_restores() {
    same_world(None).unwrap();
    if !cfg!(miri) {
        let (by_rows, by_runs) = (twins::digest::<false>(600), twins::digest::<true>(600));
        assert_eq!(by_rows, by_runs);
        assert_eq!(by_runs, DIGEST, "the digest moved: {by_runs:#x}");
    }
}

#[test]
#[cfg(debug_assertions)]
#[cfg_attr(miri, ignore = "a check of the check: run natively")]
fn seeded_a_restore_that_keeps_a_lent_pages_new_values_is_refused() {
    let why = same_world(Some(Fault::DenseLendShared)).unwrap_err();
    assert!(why.contains(&format!("tick {} ", RESTORE - EVERY)), "{why}");
}

#[test]
#[cfg(debug_assertions)]
#[cfg_attr(miri, ignore = "a check of the check: run natively")]
fn seeded_a_run_lent_one_row_short_is_refused() {
    let why = same_world(Some(Fault::DenseShortRun)).unwrap_err();
    assert!(why.contains("hashes"), "{why}");
}

// 2. Marks a reader sees.

/// What each reader of marks is given after a tick, against the revision before
/// it: the change lists the pose step, the spatial index and the renderer read,
/// and what `present` reruns.
fn seen(sim: &mut Sim) -> String {
    let since = sim.world().revision();
    sim.step(1);
    let w = sim.world();
    let changed = |list: Vec<Entity>| list.iter().map(|e| e.index).collect::<Vec<_>>();
    let text = format!(
        "{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}",
        changed(w.changed::<Count>(since).collect()),
        changed(w.changed::<Heat>(since).collect()),
        changed(w.changed::<Transform>(since).collect()),
        changed(w.changed::<WorldPose>(since).collect()),
        w.marked::<WorldPose>(since).collect::<Vec<_>>(),
        w.changed_pages::<WorldPose>(since).collect::<Vec<_>>(),
        changed(w.changed_subtrees(since)),
    );
    sim.reset_counters();
    let report = sim.present(&Settings::default());
    let c = sim.counters();
    format!(
        "{text}\n{} {} {report:?}",
        c.scopes_rerun(),
        c.look_rows_written()
    )
}

fn readers(fault: Option<Fault>) -> Check {
    for layout in LAYOUTS {
        let (mut a, mut b) = sims(layout);
        inject(&b, fault);
        for tick in 0..if cfg!(miri) { 2 } else { 40 } {
            let (rows, runs) = (seen(&mut a), seen(&mut b));
            if rows != runs {
                return Err(format!(
                    "{layout:?} tick {tick}\nby rows\n{rows}\nby runs\n{runs}"
                ));
            }
        }
    }
    Ok(())
}

#[test]
fn every_reader_sees_the_change_set_the_ordinary_traversal_leaves() {
    readers(None).unwrap();
}

#[test]
#[cfg(debug_assertions)]
#[cfg_attr(miri, ignore = "a check of the check: run natively")]
fn seeded_a_runs_last_row_unmarked_is_seen_by_a_reader() {
    let why = readers(Some(Fault::DenseSkipLastRow)).unwrap_err();
    assert!(why.contains("by runs"), "{why}");
}

// 5. A panic inside the closure.

/// What a simulation reads after its tick panicked inside the first loop: its
/// refusal, and the hash a checkpoint taken before still opens to.
fn after_panic(dense: bool) -> Result<String, String> {
    let layout = Layout {
        panic_at: 3,
        ..LAST
    };
    let (a, b) = sims(layout);
    let mut sim = if dense { b } else { a };
    sim.step(3);
    let (checkpoint, hash) = (sim.checkpoint(), sim.hash());
    let caught = catch_unwind(AssertUnwindSafe(|| sim.step(1)));
    caught.err().ok_or("the tick did not panic")?;
    let refused = catch_unwind(AssertUnwindSafe(|| sim.hash())).err();
    let refused = refused.ok_or("a poisoned simulation hashed")?;
    let why = refused
        .downcast_ref::<String>()
        .cloned()
        .unwrap_or_default();
    let opened = checkpoint.open();
    if opened.hash() != hash {
        return Err("the checkpoint taken before reads other values".into());
    }
    Ok(why)
}

#[test]
fn a_panic_poisons_the_simulation_as_a_rows_write_does_and_a_checkpoint_holds() {
    let (rows, runs) = (after_panic(false).unwrap(), after_panic(true).unwrap());
    assert!(
        !rows.is_empty() && rows == runs,
        "by rows: {rows}\nby runs: {runs}"
    );
}

// 7. The order test.

/// A dense loop that writes each `Count` from its own row, or, with `CARRIED`,
/// from a sum carried from row to row: a result that depends on the order.
#[cfg(debug_assertions)]
struct Summing<const CARRIED: bool>;

#[cfg(debug_assertions)]
impl<const CARRIED: bool> Game for Summing<CARRIED> {
    type Args = Layout;
    fn registration() -> Registration {
        Twins::<true>::registration()
    }
    fn setup(w: &mut World, l: &Layout) {
        Twins::<true>::setup(w, l);
    }
    fn tick(w: &mut World, _: &Input, _: &Layout) {
        let mut carried = 0u32;
        w.query::<(&twins::Step, &mut Count)>()
            .for_each_run(|_, (steps, counts)| {
                for (step, count) in steps.iter().zip(counts) {
                    carried = carried.wrapping_mul(31).wrapping_add(step.0);
                    count.0 = match CARRIED {
                        true => carried,
                        false => count.0.wrapping_mul(31).wrapping_add(step.0),
                    };
                }
            });
    }
}

/// Whether the order test finds `G` depends on the order of its rows, at any of
/// five seeds.
#[cfg(debug_assertions)]
fn depends<G: Game<Args = Layout>>(fault: Option<Fault>) -> bool {
    (1..=5).any(|seed| {
        let mut a = Sim::new::<G>(LAST, 5, Identity::default()).unwrap();
        let b = a.permuted(seed);
        inject(&a, fault);
        inject(&b, fault);
        let script = Script {
            events: Vec::new(),
            ticks: 4,
        };
        first_order_dependence(&a, &b, &script).is_some()
    })
}

#[test]
#[cfg(debug_assertions)]
#[cfg_attr(miri, ignore = "five seeds of the order test")]
fn the_order_test_finds_a_dense_loop_that_sums_in_order() {
    assert!(
        depends::<Summing<true>>(None),
        "a carried sum was not found"
    );
    assert!(
        !depends::<Summing<false>>(None),
        "a loop of its own rows was found"
    );
    assert!(!depends::<Twins<true>>(None), "the twin was found");
}

#[test]
#[cfg(debug_assertions)]
#[cfg_attr(miri, ignore = "a check of the check: run natively")]
fn seeded_a_dense_loop_in_entity_order_under_the_test_is_refused() {
    let found = depends::<Summing<true>>(Some(Fault::DenseKeepsOrder));
    assert!(!found, "the seed did not hide the order");
}

// 8. A development watch.

#[cfg(debug_assertions)]
fn watched(fault: Option<Fault>) -> Check {
    let (mut a, mut b) = sims(LAST);
    inject(&b, fault);
    let entity = a.world().query::<&twins::Step>().iter().nth(100).unwrap().0;
    let (ia, ib) = (a.watch::<Count>(entity), b.watch::<Count>(entity));
    a.step(3);
    b.step(3);
    let strip = |sim: &Sim, id| {
        let changes = sim.watched(id).iter();
        let changes = changes.map(|c| {
            assert!(c.at.file().ends_with("twins.rs"), "{}", c.at);
            (c.tick, c.how, c.before.clone(), c.after.clone())
        });
        changes.collect::<Vec<_>>()
    };
    let (rows, runs) = (strip(&a, &ia), strip(&b, &ib));
    match rows.len() == 3 && rows == runs {
        true => Ok(()),
        false => Err(format!("by rows {rows:?}\nby runs {runs:?}")),
    }
}

#[test]
#[cfg(debug_assertions)]
fn a_watched_row_inside_a_run_reports_its_change_as_a_guard_does() {
    watched(None).unwrap();
}

#[test]
#[cfg(debug_assertions)]
#[cfg_attr(miri, ignore = "a check of the check: run natively")]
fn seeded_a_dense_run_that_skips_watches_is_refused() {
    let why = watched(Some(Fault::DenseUnwatched)).unwrap_err();
    assert!(why.contains("by runs []"), "{why}");
}

// 10. Parentless world poses (LLP 1183.005 P2).

/// `pages` pages of entities with no parent; with `odd`, each page from the
/// second exercises a boundary case in turn: a parented child on a mixed page,
/// an absent row, a negative zero, a rotation off unit length, a non-finite
/// value, and a rotation with a zero component.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
struct Field {
    pages: u32,
    odd: bool,
}

struct Poses;

impl Game for Poses {
    type Args = Field;
    fn registration() -> Registration {
        Registration::new().list(twins::list())
    }
    fn setup(w: &mut World, f: &Field) {
        let mut all = Vec::new();
        for i in 0..f.pages * 512 {
            let axis = Vec3::new(0.5, 1.0 + (i % 3) as f32, 0.25).normalize_or_zero();
            let mut pose = Pose::IDENTITY;
            pose.translation = Vec3::new(i as f32 + 0.5, 1.0, -2.0);
            pose.rotation = Quat::from_axis_angle(axis, 0.2 + (i % 7) as f32 * 0.05);
            let (page, row) = (i / 512, i % 512);
            let odd = f.odd && row == 77;
            match page {
                3 if odd => pose.translation.x = -0.0,
                4 if odd => pose.rotation.w *= 1.01,
                5 if odd => pose.scale.z = f32::INFINITY,
                6 if odd => pose.rotation = Quat::from_axis_angle(Vec3::Z, 0.5),
                _ => {}
            }
            let e = w.spawn((Transform(pose), Heat(i)));
            all.push(e);
            if page == 1 && odd {
                w.set_parent(e, Some(all[i as usize - 1])).unwrap();
            }
            if page == 2 && odd {
                w.despawn(e);
            }
        }
    }
    fn tick(w: &mut World, _: &Input, _: &Field) {
        w.query::<&mut Transform>()
            .for_each(|mut t| t.0.translation.y += 1.0);
    }
}

/// Every entity's world pose, as bits, via both query and page-run reads.
fn poses(sim: &Sim) -> Vec<(u32, [u32; 10])> {
    let w = sim.world();
    let bits = |p: &Pose| {
        let (t, r, s) = (p.translation, p.rotation, p.scale);
        [t.x, t.y, t.z, r.x, r.y, r.z, r.w, s.x, s.y, s.z].map(f32::to_bits)
    };
    let by_query: Vec<_> = w
        .query::<&WorldPose>()
        .iter()
        .map(|(e, p)| (e.index, bits(&p.0)))
        .collect();
    let pages = w.pages::<WorldPose>();
    let mut by_pages = Vec::with_capacity(by_query.len());
    for page in 0..pages.len() {
        if let Some(p) = pages.page(page) {
            p.for_each_run(0..pages.rows(), |start, slice| {
                for (k, pose) in slice.iter().enumerate() {
                    by_pages.push(((page * pages.rows() + start + k) as u32, bits(&pose.0)));
                }
            });
        }
    }
    assert_eq!(by_query, by_pages, "query and page-run reads differ");
    by_query
}

/// Parentless entities read `Transform` bit-for-bit across pure and mixed pages;
/// parented entities match full composition bit-for-bit.
fn fallback_matches_composition() -> Check {
    // Under Miri, a whole page, a mixed page with a parented child, and one with a hole.
    let pages = if cfg!(miri) { 3 } else { 8 };
    let field = Field { pages, odd: true };
    let mut sim = Sim::new::<Poses>(field, 1, Identity::default()).map_err(|e| e.to_string())?;
    let mut walked = Sim::new::<Poses>(field, 1, Identity::default()).map_err(|e| e.to_string())?;
    #[cfg(debug_assertions)]
    walked.inject_hier(HierFault::SearchRoots);
    for tick in 0..if cfg!(miri) { 2 } else { 4 } {
        let (got, want) = (poses(&sim), poses(&walked));
        if got != want {
            let first = got.iter().zip(&want).find(|(a, b)| a != b);
            return Err(format!(
                "tick {tick}: first difference between fallback and walked: {first:?}"
            ));
        }
        let w = sim.world();
        for (e, (t, p)) in w.query::<(&Transform, &WorldPose)>().iter() {
            if w.parent(e).is_none() {
                let tb = [
                    t.0.translation.x,
                    t.0.translation.y,
                    t.0.translation.z,
                    t.0.rotation.x,
                    t.0.rotation.y,
                    t.0.rotation.z,
                    t.0.rotation.w,
                    t.0.scale.x,
                    t.0.scale.y,
                    t.0.scale.z,
                ]
                .map(f32::to_bits);
                let pb = [
                    p.0.translation.x,
                    p.0.translation.y,
                    p.0.translation.z,
                    p.0.rotation.x,
                    p.0.rotation.y,
                    p.0.rotation.z,
                    p.0.rotation.w,
                    p.0.scale.x,
                    p.0.scale.y,
                    p.0.scale.z,
                ]
                .map(f32::to_bits);
                if tb != pb {
                    return Err(format!(
                        "tick {tick}: parentless {e} world pose != transform"
                    ));
                }
            }
        }
        sim.step(1);
        walked.step(1);
    }
    Ok(())
}

#[test]
fn parentless_world_poses_read_transform_and_parented_compose() {
    fallback_matches_composition().unwrap();
}

/// Stated before the run: a tick that writes every transform of `pages` whole
/// pages of entities with no parent prepares and copies only `Transform` pages;
/// the pose step propagates zero rows and writes zero derived bytes.
#[cfg(debug_assertions)]
fn fallback_pose_cost(fault: Option<HierFault>) -> Check {
    for pages in [8u32, 64] {
        let field = Field { pages, odd: false };
        let mut sim =
            Sim::new::<Poses>(field, 1, Identity::default()).map_err(|e| e.to_string())?;
        fault.into_iter().for_each(|f| sim.inject_hier(f));
        sim.step(2);
        let _held = sim.checkpoint();
        sim.reset_counters();
        sim.step(1);
        let (c, n) = (sim.counters(), pages as u64 * 512);
        let law = c.rows_marked() == n
            && c.rows_propagated() == 0
            && c.pages_prepared() == pages as u64
            && c.pages_copied() == pages as u64
            && c.derived_bytes_written() == 0
            && c.derived_presence_writes() == 0;
        if !law {
            return Err(format!(
                "{pages} pages: {} rows marked, {} propagated, {} pages prepared, \
                 {} pages copied, {} bytes derived, {} presence words written",
                c.rows_marked(),
                c.rows_propagated(),
                c.pages_prepared(),
                c.pages_copied(),
                c.derived_bytes_written(),
                c.derived_presence_writes()
            ));
        }
    }
    Ok(())
}

#[test]
#[cfg(debug_assertions)]
#[cfg_attr(miri, ignore = "64 pages of entities")]
fn parentless_poses_cost_zero_propagation_and_zero_derived_bytes() {
    fallback_pose_cost(None).unwrap();
}

#[test]
#[cfg(debug_assertions)]
#[cfg_attr(miri, ignore = "64 pages of entities")]
fn seeded_walking_parentless_poses_is_refused() {
    let why = fallback_pose_cost(Some(HierFault::SearchRoots)).unwrap_err();
    assert!(why.contains("4096 propagated"), "{why}");
}
