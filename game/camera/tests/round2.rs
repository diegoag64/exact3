//! Round 2 acceptance checks for `exact-game-camera`:
//! 1. Copies share no mutable clearance state (independent `clone_clearance` at tick 100).
//! 2. Zero-duration transitions are cuts (one-shot `cut` + fresh destination) through
//!    `Shake<Blend>`, `Director`, and `Box<dyn Rig>`.
//! 3. Empty views hold the first shot unchanged and cut wrapped rigs on recovery.
//! 4. `Director` holds at most one blend in flight across 100,000 flips and stays continuous.
//! 6. Every rig in this crate is `Clone` and a slot copy downcasts to its own type.

#[macro_use]
mod common;

use common::script::{hero_of, mode_of, Aim, Focus, Mode, Stage, StageArgs, Trauma};
use common::Shared as Cell;
use common::Shared as RefCell;
use common::*;
use exact_game_camera::*;
use exact_game_core::math::{Lerp, Pose, Vec2, Vec3};
use exact_game_core::*;
use std::any::Any;
use std::sync::Arc as Rc;

// ---------------------------------------------------------------------------
// 1. Copy shares nothing a step can change (clearance isolation at tick 100).
// ---------------------------------------------------------------------------

struct CountingClearance {
    count: Rc<Cell<u32>>,
    clones: Rc<RefCell<Vec<Rc<Cell<u32>>>>>,
}

impl Clearance for CountingClearance {
    fn clear(&self, _w: &Read, _from: Vec3, _to: Vec3) -> f32 {
        let n = self.count.get() + 1;
        self.count.set(n);
        if n % 2 == 1 {
            0.5
        } else {
            1.0
        }
    }

    fn clone_clearance(&self) -> Box<dyn Clearance> {
        let fresh = Rc::new(Cell::new(self.count.get()));
        self.clones.borrow_mut().push(fresh.clone());
        Box::new(CountingClearance {
            count: fresh,
            clones: self.clones.clone(),
        })
    }
}

fn check_clearance_copy_isolation(#[allow(unused_variables)] fault: Seed) -> Check {
    let mut sim =
        Sim::new::<Stage>(StageArgs { scripted: true }, 23, Identity::default()).expect("stage");
    let hero = hero_of(&sim.world());
    let size = Size {
        width: 800.0,
        height: 600.0,
    };

    // Part A: CountingClearance copied at tick 100; copy's count must not move when original steps.
    let orig_count = Rc::new(Cell::new(0u32));
    let clones = Rc::new(RefCell::new(Vec::new()));
    let clearance = CountingClearance {
        count: orig_count.clone(),
        clones: clones.clone(),
    };
    let mut orig = Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
        .distance(10.0)
        .distance_half_lives(0.0, 0.0)
        .clearance(clearance);
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        orig = orig.seeded(f);
    }

    for t in 0..100u64 {
        sim.step(1);
        let _ = orig.step(&sim.world(), &full_tick(t, size));
    }
    ensure!(
        orig_count.get() == 100,
        "expected 100 clearance calls before copy, got {}",
        orig_count.get()
    );

    let mut copy_typed = orig.clone();
    let mut copy_boxed = orig.clone_rig();
    let typed_count = clones
        .borrow()
        .first()
        .cloned()
        .unwrap_or_else(|| orig_count.clone());
    let boxed_count = clones
        .borrow()
        .get(1)
        .cloned()
        .unwrap_or_else(|| orig_count.clone());
    ensure!(
        typed_count.get() == 100 && boxed_count.get() == 100,
        "copied clearance counts did not start at 100 (typed={}, boxed={})",
        typed_count.get(),
        boxed_count.get()
    );

    // Step original 5 ticks ahead; copies' counts must stay at 100.
    sim.step(1);
    let cp100 = sim.checkpoint();
    let orig_100 = orig.step(&sim.world(), &full_tick(100, size));
    for t in 101..105u64 {
        sim.step(1);
        let _ = orig.step(&sim.world(), &full_tick(t, size));
    }
    ensure!(
        orig_count.get() == 105,
        "expected original count 105 after 5 extra steps, got {}",
        orig_count.get()
    );
    ensure!(
        typed_count.get() == 100 && boxed_count.get() == 100,
        "copy's clearance count moved when original stepped (typed={}, boxed={})",
        typed_count.get(),
        boxed_count.get()
    );
    ensure!(
        clones.borrow().len() == 2,
        "Orbit clone did not invoke clone_clearance (clones created: {})",
        clones.borrow().len()
    );

    // Step copies on tick 100's world: counts move 100 -> 101 and shots match orig_100 bit for bit.
    let sim100 = cp100.open();
    let w100 = sim100.world();
    let typed_100 = copy_typed.step(&w100, &full_tick(100, size));
    let boxed_100 = copy_boxed.step(&w100, &full_tick(100, size));
    ensure!(
        typed_count.get() == 101 && boxed_count.get() == 101,
        "copy's count did not advance to 101 on its own step (typed={}, boxed={})",
        typed_count.get(),
        boxed_count.get()
    );
    ensure!(
        same_shot_bits(orig_100, typed_100) && same_shot_bits(orig_100, boxed_100),
        "copied Orbit shot differed from original at tick 100"
    );

    // Part B: Closure capturing a value `Cell<u32>` is independently cloned with `Orbit`.
    let calls = Cell::new(0u32);
    let mut cell_orbit = Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
        .distance(10.0)
        .distance_half_lives(0.0, 0.0)
        .clearance(move |_w: &Read, _from: Vec3, _to: Vec3| {
            let n = calls.get() + 1;
            calls.set(n);
            if n % 2 == 1 {
                0.5
            } else {
                1.0
            }
        });
    #[cfg(debug_assertions)]
    if let Some(f) = fault {
        cell_orbit = cell_orbit.seeded(f);
    }
    for t in 0..100u64 {
        let _ = cell_orbit.step(&w100, &full_tick(t, size));
    }
    let mut cell_copy = cell_orbit.clone_rig();
    let a = cell_orbit.step(&w100, &full_tick(100, size));
    let b = cell_copy.step(&w100, &full_tick(100, size));
    ensure!(
        same_shot_bits(a, b),
        "closure-captured Cell clearance shared state across Orbit clone: orig={a:?}, copy={b:?}"
    );
    Ok(())
}

#[test]
fn check_r2_1_copy_shares_no_clearance_state() {
    check_clearance_copy_isolation(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_1_shared_clearance_copy_refused() {
    refused(
        check_clearance_copy_isolation(Some(CameraFault::CloneSharesClearance)),
        "clearance count moved when original stepped",
    );
}

// ---------------------------------------------------------------------------
// 2. Zero-duration transitions are cuts through Shake<Blend>, Director, Box<dyn Rig>.
// ---------------------------------------------------------------------------

fn make_moving_follow(sim: &mut Sim, hero: Entity, size: Size) -> Follow {
    move_hero(sim, hero, Vec3::ZERO);
    sim.step(1);
    let mut f = Follow::new(hero, Lens::orthographic(20.0))
        .offset(Vec3::new(0.0, 0.0, 10.0))
        .half_life(10.0);
    let _ = f.step(&sim.world(), &full_tick(0, size));
    move_hero(sim, hero, Vec3::new(40.0, -15.0, 0.0));
    sim.step(1);
    let _ = f.step(&sim.world(), &full_tick(1, size));
    f
}

fn verify_one_cut_fresh(
    rig: &mut dyn Rig,
    w: &Read,
    hero: Entity,
    size: Size,
    label: &str,
) -> Check {
    let mut fresh = Follow::new(hero, Lens::orthographic(20.0))
        .offset(Vec3::new(0.0, 0.0, 10.0))
        .half_life(10.0);
    let want0 = fresh.step(w, &full_tick(2, size));
    let want1 = fresh.step(w, &full_tick(3, size));

    let s0 = rig.step(w, &full_tick(2, size));
    ensure!(
        s0.cut,
        "{label}: did not report Shot::cut on transition tick"
    );
    ensure!(
        same_camera_bits(s0.camera, want0.camera) && s0.moving == want0.moving,
        "{label}: destination was not reset to fresh state: got={s0:?}, want={want0:?}"
    );
    let s1 = rig.step(w, &full_tick(3, size));
    ensure!(!s1.cut, "{label}: kept Shot::cut set on following tick");
    ensure!(
        same_camera_bits(s1.camera, want1.camera) && s1.moving == want1.moving,
        "{label}: follow-up shot differed from fresh: got={s1:?}, want={want1:?}"
    );
    Ok(())
}

fn check_zero_duration_is_cut(#[allow(unused_variables)] fault: Seed) -> Check {
    let (mut sim, hero) = new_stage();
    let size = Size {
        width: 800.0,
        height: 600.0,
    };
    let cam_a = Camera::new(
        Pose {
            translation: Vec3::new(-50.0, 0.0, 10.0),
            ..Pose::IDENTITY
        },
        Lens::orthographic(10.0),
    );
    let make_probe =
        |steps: Rc<Cell<u32>>, dropped: Rc<Cell<bool>>| ProbeRig::new(cam_a, steps, dropped);
    let apply_fault = |b: Blend| {
        #[cfg(debug_assertions)]
        let b = match fault {
            Some(f) => b.seeded(f),
            None => b,
        };
        b
    };

    // 1. Blend::between(a, moving_b, 0, curve) directly, in Shake<Blend>, Director, Box<dyn Rig>.
    let (sa, da) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(false)));
    let moving = make_moving_follow(&mut sim, hero, size);
    let w = sim.world();
    let mut b_direct = apply_fault(Blend::between(
        make_probe(sa.clone(), da.clone()),
        moving,
        0,
        Curve::EaseInOut,
    ));
    ensure!(
        da.get() && sa.get() == 0 && !b_direct.is_blending(),
        "Blend::between(_, _, 0, _) did not drop `from` immediately"
    );
    verify_one_cut_fresh(&mut b_direct, &w, hero, size, "Blend::between(0)")?;

    let moving = make_moving_follow(&mut sim, hero, size);
    let w = sim.world();
    let mut sb_between = Shake::new::<Trauma>(
        apply_fault(Blend::between(
            make_probe(Rc::new(Cell::new(0)), Rc::new(Cell::new(false))),
            moving,
            0,
            Curve::Linear,
        )),
        hero,
        |t| t.0,
        11,
    );
    verify_one_cut_fresh(&mut sb_between, &w, hero, size, "Shake<Blend::between(0)>")?;

    let moving = make_moving_follow(&mut sim, hero, size);
    let w = sim.world();
    let mut dir_between = Director::new(
        vec![
            Box::new(apply_fault(Blend::between(
                make_probe(Rc::new(Cell::new(0)), Rc::new(Cell::new(false))),
                moving,
                0,
                Curve::Step,
            ))),
            Box::new(make_probe(Rc::new(Cell::new(0)), Rc::new(Cell::new(false)))),
        ],
        mode_of,
    );
    verify_one_cut_fresh(
        &mut dir_between,
        &w,
        hero,
        size,
        "Director<Blend::between(0)>",
    )?;

    let moving = make_moving_follow(&mut sim, hero, size);
    let w = sim.world();
    let mut boxed_between: Box<dyn Rig> = Box::new(apply_fault(Blend::between(
        make_probe(Rc::new(Cell::new(0)), Rc::new(Cell::new(false))),
        moving,
        0,
        Curve::EaseOut,
    )));
    verify_one_cut_fresh(&mut boxed_between, &w, hero, size, "Box<Blend::between(0)>")?;

    // 2. Blend::blend_to(moving_b, 0, curve) through Shake<Blend>, Director, and Box<dyn Rig>.
    let moving = make_moving_follow(&mut sim, hero, size);
    let w = sim.world();
    let (sa, da) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(false)));
    let mut sb = Shake::new::<Trauma>(
        apply_fault(Blend::of(make_probe(sa.clone(), da.clone()))),
        hero,
        |t| t.0,
        22,
    );
    let _ = sb.step(&w, &full_tick(1, size));
    sb.inner_mut().blend_to(moving, 0, Curve::EaseInOut);
    ensure!(
        da.get() && !sb.inner().is_blending(),
        "blend_to(_, 0, _) did not drop previous rig immediately"
    );
    verify_one_cut_fresh(&mut sb, &w, hero, size, "Shake<Blend>::blend_to(0)")?;

    let moving = make_moving_follow(&mut sim, hero, size);
    let w = sim.world();
    let mut b_for_dir = apply_fault(Blend::of(make_probe(
        Rc::new(Cell::new(0)),
        Rc::new(Cell::new(false)),
    )));
    let _ = b_for_dir.step(&w, &full_tick(1, size));
    b_for_dir.blend_to(moving, 0, Curve::Linear);
    let mut dir_to = Director::new(
        vec![
            Box::new(b_for_dir),
            Box::new(make_probe(Rc::new(Cell::new(0)), Rc::new(Cell::new(false)))),
        ],
        mode_of,
    );
    verify_one_cut_fresh(&mut dir_to, &w, hero, size, "Director<blend_to(0)>")?;

    let moving = make_moving_follow(&mut sim, hero, size);
    let w = sim.world();
    let (sa, da) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(false)));
    let (sb_s, db) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(false)));
    let mut b_for_box = apply_fault(Blend::between(
        make_probe(sa, da.clone()),
        make_probe(sb_s, db.clone()),
        10,
        Curve::Linear,
    ));
    let _ = b_for_box.step(&w, &full_tick(1, size));
    b_for_box.blend_to(moving, 0, Curve::Step);
    ensure!(
        da.get() && db.get() && !b_for_box.is_blending(),
        "blend_to(_, 0, _) mid-blend did not drop both prior rigs immediately"
    );
    let mut boxed_to: Box<dyn Rig> = Box::new(b_for_box);
    verify_one_cut_fresh(&mut boxed_to, &w, hero, size, "Box<blend_to(0)>")?;
    Ok(())
}

#[test]
fn check_r2_2_zero_duration_is_cut() {
    check_zero_duration_is_cut(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_2_zero_between_no_cut_refused() {
    refused(
        check_zero_duration_is_cut(Some(CameraFault::DropCut)),
        "did not report Shot::cut",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_2_zero_blend_to_skips_reset_refused() {
    refused(
        check_zero_duration_is_cut(Some(CameraFault::ZeroBlendSkipsReset)),
        "not reset to fresh",
    );
}

// ---------------------------------------------------------------------------
// 3. Empty view holds first shot unchanged and cuts wrapped rig on recovery.
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct CountingRig {
    steps: u32,
    pending_cut: bool,
}

impl CountingRig {
    fn new() -> Self {
        Self {
            steps: 0,
            pending_cut: false,
        }
    }
}

impl Rig for CountingRig {
    fn step(&mut self, _w: &Read, _at: &RigTick) -> Shot {
        self.steps += 1;
        let cut = std::mem::take(&mut self.pending_cut);
        let cam = Camera::new(
            Pose {
                translation: Vec3::new(self.steps as f32 * 10.0, 0.0, 10.0),
                ..Pose::IDENTITY
            },
            Lens::orthographic(20.0),
        );
        Shot::new(cam, cut, self.steps < 5)
    }
    fn cut(&mut self) {
        self.steps = 0;
        self.pending_cut = true;
    }
    fn clone_rig(&self) -> Box<dyn Rig> {
        Box::new(self.clone())
    }
}

fn check_empty_view_cuts_inner(#[allow(unused_variables)] fault: Seed) -> Check {
    let (mut sim, hero) = new_stage();
    sim.edit(|w| {
        *w.require_mut::<Trauma>(hero) = Trauma(0.6);
    });
    sim.step(1);
    let w = sim.world();
    let normal = Size {
        width: 800.0,
        height: 600.0,
    };
    let zero_size = full_tick(
        1,
        Size {
            width: 0.0,
            height: 0.0,
        },
    );
    let zero_safe = inset_tick(
        2,
        Size {
            width: 100.0,
            height: 100.0,
        },
        Insets {
            left: 60.0,
            right: 60.0,
            top: 0.0,
            bottom: 0.0,
        },
    );

    let make_shake = || {
        let s = Shake::new::<Trauma>(CountingRig::new(), hero, |t| t.0, 77);
        #[cfg(debug_assertions)]
        let s = match fault {
            Some(f) => s.seeded(f),
            None => s,
        };
        s
    };

    // Subcase A: normal -> empty (zero size) -> empty (zero safe) -> recovery vs fresh.
    let mut shake = make_shake();
    let s0 = shake.step(&w, &full_tick(0, normal));
    ensure!(shake.inner().steps == 1, "initial inner step count != 1");
    let e1 = shake.step(&w, &zero_size);
    ensure!(
        same_camera_bits(e1.camera, s0.camera) && !e1.cut && !e1.moving,
        "zero-size view did not hold shot: {e1:?}"
    );
    ensure!(
        shake.inner().steps == 1,
        "Shake stepped inner rig while view had no room (steps={})",
        shake.inner().steps
    );
    let e2 = shake.step(&w, &zero_safe);
    ensure!(
        same_camera_bits(e2.camera, s0.camera) && !e2.cut && !e2.moving,
        "zero-safe view did not hold shot: {e2:?}"
    );
    ensure!(
        shake.inner().steps == 1,
        "Shake stepped inner rig on zero-safe view (steps={})",
        shake.inner().steps
    );

    let mut fresh = Shake::new::<Trauma>(CountingRig::new(), hero, |t| t.0, 77);
    let rec3 = shake.step(&w, &full_tick(3, normal));
    let want3 = fresh.step(&w, &full_tick(3, normal));
    ensure!(rec3.cut, "recovery shot did not report cut");
    ensure!(
        shake.inner().steps == 1,
        "recovery did not cut inner CountingRig (steps={}, expected 1)",
        shake.inner().steps
    );
    ensure!(
        same_camera_bits(rec3.camera, want3.camera) && rec3.moving == want3.moving,
        "recovery shot {rec3:?} != fresh {want3:?}"
    );
    let rec4 = shake.step(&w, &full_tick(4, normal));
    let want4 = fresh.step(&w, &full_tick(4, normal));
    ensure!(
        !rec4.cut && same_shot_bits(rec4, want4),
        "tick after recovery differed from fresh"
    );

    // Subcase B: empty on very first tick -> empty again -> room returns vs fresh.
    let mut shake_empty = make_shake();
    let f0 = shake_empty.step(&w, &zero_size);
    ensure!(
        !f0.cut && !f0.moving,
        "first empty shot moved or cut: {f0:?}"
    );
    let f1 = shake_empty.step(&w, &zero_size);
    let f2 = shake_empty.step(&w, &zero_safe);
    ensure!(
        same_shot_bits(f1, f0) && same_shot_bits(f2, f0),
        "held first empty shot changed while moving=false: f0={f0:?}, f1={f1:?}, f2={f2:?}"
    );
    ensure!(
        shake_empty.inner().steps == 1,
        "Shake stepped inner rig repeatedly while starting empty (steps={})",
        shake_empty.inner().steps
    );

    let mut fresh_b = Shake::new::<Trauma>(CountingRig::new(), hero, |t| t.0, 77);
    let b3 = shake_empty.step(&w, &full_tick(3, normal));
    let want_b3 = fresh_b.step(&w, &full_tick(3, normal));
    ensure!(b3.cut, "recovery from initial empty did not report cut");
    ensure!(
        shake_empty.inner().steps == 1
            && same_camera_bits(b3.camera, want_b3.camera)
            && b3.moving == want_b3.moving,
        "recovery from initial empty {b3:?} (steps={}) != fresh {want_b3:?}",
        shake_empty.inner().steps
    );
    let b4 = shake_empty.step(&w, &full_tick(4, normal));
    let want_b4 = fresh_b.step(&w, &full_tick(4, normal));
    ensure!(
        !b4.cut && same_shot_bits(b4, want_b4),
        "tick after initial-empty recovery differed from fresh"
    );

    // Also verify Blend and Director hold the first empty shot unchanged and cut on recovery.
    let mut blend_e = Blend::of(CountingRig::new());
    let bf0 = blend_e.step(&w, &zero_size);
    let bf1 = blend_e.step(&w, &zero_safe);
    ensure!(
        same_shot_bits(bf0, bf1) && !bf0.moving,
        "Blend did not hold first empty shot unchanged"
    );
    let mut fresh_c = CountingRig::new();
    let br = blend_e.step(&w, &full_tick(3, normal));
    let want_c = fresh_c.step(&w, &full_tick(3, normal));
    ensure!(
        br.cut && same_camera_bits(br.camera, want_c.camera) && br.moving == want_c.moving,
        "Blend recovery differed from fresh: {br:?} vs {want_c:?}"
    );

    let mut dir_e = Director::new(vec![Box::new(CountingRig::new())], |_| 0);
    let df0 = dir_e.step(&w, &zero_size);
    let df1 = dir_e.step(&w, &zero_safe);
    ensure!(
        same_shot_bits(df0, df1) && !df0.moving,
        "Director did not hold first empty shot unchanged"
    );
    let dr = dir_e.step(&w, &full_tick(3, normal));
    ensure!(
        dr.cut && same_camera_bits(dr.camera, want_c.camera) && dr.moving == want_c.moving,
        "Director recovery differed from fresh: {dr:?} vs {want_c:?}"
    );
    Ok(())
}

#[test]
fn check_r2_3_empty_view_holds_first_and_cuts_inner() {
    check_empty_view_cuts_inner(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_3_empty_steps_inner_refused() {
    refused(
        check_empty_view_cuts_inner(Some(CameraFault::ShakeEmptyStepsInner)),
        "while view had no room",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_3_empty_recovery_skips_cut_refused() {
    refused(
        check_empty_view_cuts_inner(Some(CameraFault::ShakeEmptySkipsCut)),
        "did not cut inner CountingRig",
    );
}

// ---------------------------------------------------------------------------
// 4. Director holds one blend: continuous at mid-blend switch, bounded over 100,000 flips.
// ---------------------------------------------------------------------------

fn check_director_one_blend(#[allow(unused_variables)] fault: Seed) -> Check {
    let size = Size {
        width: 800.0,
        height: 600.0,
    };
    let make_world = |m: u8| {
        let (mut sim, hero) = new_stage();
        sim.edit(|w| {
            *w.require_mut::<Mode>(hero) = Mode(m);
        });
        sim.step(1);
        sim
    };
    let sim0 = make_world(0);
    let sim1 = make_world(1);
    let sim2 = make_world(2);
    let (w0, w1, w2) = (sim0.world(), sim1.world(), sim2.world());

    let cam = |x: f32, y: f32| {
        Camera::new(
            Pose {
                translation: Vec3::new(x, y, 10.0),
                ..Pose::IDENTITY
            },
            Lens::orthographic(20.0),
        )
    };
    let make_dir = |cams: &[Camera], dur: u32| {
        let rigs: Vec<Box<dyn Rig>> = cams
            .iter()
            .map(|&c| {
                Box::new(ProbeRig::new(
                    c,
                    Rc::new(Cell::new(0)),
                    Rc::new(Cell::new(false)),
                )) as Box<dyn Rig>
            })
            .collect();
        let d = Director::new(rigs, mode_of).blend(dur, Curve::Linear);
        #[cfg(debug_assertions)]
        let d = match fault {
            Some(f) => d.seeded(f),
            None => d,
        };
        d
    };

    // Part A: Mid-blend switch starts from the running blend's current camera (held fixed).
    let mut dir = make_dir(&[cam(0.0, 0.0), cam(100.0, 0.0), cam(0.0, 100.0)], 100);
    let _ = dir.step(&w0, &full_tick(0, size));
    let mut at_50 = cam(0.0, 0.0);
    for t in 1..=50u64 {
        at_50 = dir.step(&w1, &full_tick(t, size)).camera;
    }
    ensure!(
        (at_50.pose.translation - Vec3::new(50.0, 0.0, 10.0)).length() < 1e-4,
        "expected halfway position (50, 0, 10), got {:?}",
        at_50.pose.translation
    );
    let s51 = dir.step(&w2, &full_tick(51, size));
    let want51 = Vec3::new(50.0, 0.0, 10.0).lerp(Vec3::new(0.0, 100.0, 10.0), 1.0 / 100.0);
    ensure!(
        (s51.camera.pose.translation - want51).length() < 1e-4,
        "mid-blend switch at tick 51 gave {:?}, expected continuous fixed-from {want51:?}",
        s51.camera.pose.translation
    );
    ensure!(
        s51.moving && !s51.cut,
        "mid-blend switch flags wrong: {s51:?}"
    );
    #[cfg(debug_assertions)]
    ensure!(
        dir.blend_nodes() <= 1,
        "director blend nodes grew to {} (expected <= 1)",
        dir.blend_nodes()
    );
    let s52 = dir.step(&w2, &full_tick(52, size));
    let want52 = Vec3::new(50.0, 0.0, 10.0).lerp(Vec3::new(0.0, 100.0, 10.0), 2.0 / 100.0);
    ensure!(
        (s52.camera.pose.translation - want52).length() < 1e-4,
        "tick 52 after mid-blend switch gave {:?}, expected {want52:?}",
        s52.camera.pose.translation
    );
    let mut final_s = s52;
    for t in 53..=150u64 {
        final_s = dir.step(&w2, &full_tick(t, size));
    }
    ensure!(
        same_camera_bits(final_s.camera, cam(0.0, 100.0)) && !final_s.moving && !dir.is_blending(),
        "mid-blend switch did not settle cleanly on rig 2: {final_s:?}"
    );
    #[cfg(debug_assertions)]
    ensure!(
        dir.blend_nodes() == 0,
        "settled director still held {} blend nodes",
        dir.blend_nodes()
    );

    // Part B: 100,000 alternating flips with long duration use bounded nodes, no recursion,
    // and stay continuous at every switch.
    const FLIPS: u64 = 100_000;
    const LONG_DUR: u32 = 1_000_000;
    let max_step = 100.0 / (LONG_DUR as f32) + 1e-4;
    let mut chatter = make_dir(&[cam(0.0, 0.0), cam(100.0, 0.0)], LONG_DUR);
    let mut prev = chatter.step(&w0, &full_tick(0, size)).camera;
    for t in 1..=FLIPS {
        let w = if t % 2 == 1 { &w1 } else { &w0 };
        let shot = chatter.step(w, &full_tick(t, size));
        #[cfg(debug_assertions)]
        ensure!(
            chatter.blend_nodes() <= 1,
            "tick {t}: director blend nodes grew to {} (expected <= 1)",
            chatter.blend_nodes()
        );
        let delta = (shot.camera.pose.translation - prev.pose.translation).length();
        ensure!(
            delta <= max_step,
            "tick {t}: discontinuous jump {delta} > {max_step} on switch"
        );
        ensure!(
            shot.moving && !shot.cut,
            "tick {t}: expected moving=true, cut=false during chatter blend"
        );
        prev = shot.camera;
    }
    // Clone and step after 100,000 flips to verify bounded memory and non-recursive clone/drop.
    let mut cloned = chatter.clone();
    let after_orig = chatter.step(&w1, &full_tick(FLIPS + 1, size));
    let after_copy = cloned.step(&w1, &full_tick(FLIPS + 1, size));
    ensure!(
        same_shot_bits(after_orig, after_copy),
        "cloned director differed after 100,000 flips"
    );
    Ok(())
}

#[test]
fn check_r2_4_director_holds_one_blend_across_100k_flips() {
    check_director_one_blend(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_4_director_nesting_refused() {
    refused(
        check_director_one_blend(Some(CameraFault::DirectorNestsBlends)),
        "blend nodes grew",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_4_director_switch_jump_refused() {
    refused(
        check_director_one_blend(Some(CameraFault::DirectorSwitchJumps)),
        "mid-blend switch",
    );
}

// ---------------------------------------------------------------------------
// 6. Every rig in this crate is Clone and a slot copy downcasts to its own type.
// ---------------------------------------------------------------------------

trait RigSlot: Rig {
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn clone_slot(&self) -> Box<dyn RigSlot>;
    #[cfg(debug_assertions)]
    fn clone_erased(&self) -> Box<dyn RigSlot>;
}

impl<T: Rig + Clone> RigSlot for T {
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn clone_slot(&self) -> Box<dyn RigSlot> {
        Box::new(self.clone())
    }
    #[cfg(debug_assertions)]
    fn clone_erased(&self) -> Box<dyn RigSlot> {
        Box::new(Rig::clone_rig(self))
    }
}

#[derive(Clone)]
struct SentinelRig;

impl Rig for SentinelRig {
    fn step(&mut self, _w: &Read, _at: &RigTick) -> Shot {
        Shot::new(
            Camera::new(Pose::IDENTITY, Lens::orthographic(1.0)),
            false,
            false,
        )
    }
    fn cut(&mut self) {}
    fn clone_rig(&self) -> Box<dyn Rig> {
        Box::new(self.clone())
    }
}

fn verify_slot_copy<T: Rig + Clone>(
    rig: T,
    w: &Read,
    size: Size,
    #[allow(unused_variables)] erase_type: bool,
    label: &str,
) -> Check {
    let mut slot: Box<dyn RigSlot> = Box::new(rig);
    let _ = slot.step(w, &full_tick(0, size));
    #[cfg(debug_assertions)]
    let mut copy = if erase_type {
        slot.clone_erased()
    } else {
        slot.clone_slot()
    };
    #[cfg(not(debug_assertions))]
    let mut copy = slot.clone_slot();

    ensure!(
        copy.as_any_mut().downcast_mut::<SentinelRig>().is_none(),
        "{label}: copy wrongly downcast to SentinelRig"
    );
    let typed = copy
        .as_any_mut()
        .downcast_mut::<T>()
        .ok_or_else(|| format!("{label}: copy lost its concrete type on downcast"))?;

    let orig_shot = slot.step(w, &full_tick(1, size));
    let copy_shot = typed.step(w, &full_tick(1, size));
    ensure!(
        same_shot_bits(orig_shot, copy_shot),
        "{label}: downcast copy shot differed from original"
    );
    Ok(())
}

fn check_every_rig_downcasts(erase_type: bool) -> Check {
    let mut sim =
        Sim::new::<Stage>(StageArgs { scripted: true }, 31, Identity::default()).expect("stage");
    sim.step(1);
    let hero = hero_of(&sim.world());
    let w = sim.world();
    let size = Size {
        width: 800.0,
        height: 600.0,
    };

    let mk_follow = || {
        Follow::new(hero, Lens::orthographic(20.0))
            .offset(Vec3::new(0.0, 0.0, 10.0))
            .dead_zone(Vec2::new(0.2, 0.2))
            .half_life(4.0)
    };
    let mk_orbit = || {
        Orbit::new::<Aim>(hero, Lens::perspective(1.0, 0.1), |a| (a.yaw, a.pitch))
            .distance(10.0)
            .aim_half_life(4.0)
            .clearance(|_: &Read, _, _| 0.8)
    };
    let mk_frame = || Frame::new::<Focus>(Lens::orthographic(20.0)).half_life(4.0);
    let mk_blend = || Blend::between(mk_follow(), mk_orbit(), 8, Curve::Linear);
    let mk_dir = || {
        Director::new(vec![Box::new(mk_follow()), Box::new(mk_orbit())], mode_of)
            .blend(6, Curve::EaseInOut)
    };

    verify_slot_copy::<Follow>(mk_follow(), &w, size, erase_type, "Follow")?;
    verify_slot_copy::<Orbit>(mk_orbit(), &w, size, erase_type, "Orbit")?;
    verify_slot_copy::<Frame>(mk_frame(), &w, size, erase_type, "Frame")?;
    verify_slot_copy::<Blend>(mk_blend(), &w, size, erase_type, "Blend")?;
    verify_slot_copy::<Director>(mk_dir(), &w, size, erase_type, "Director")?;
    verify_slot_copy::<Shake<Follow>>(
        Shake::new::<Trauma>(mk_follow(), hero, |t| t.0, 1),
        &w,
        size,
        erase_type,
        "Shake<Follow>",
    )?;
    verify_slot_copy::<Shake<Orbit>>(
        Shake::new::<Trauma>(mk_orbit(), hero, |t| t.0, 2),
        &w,
        size,
        erase_type,
        "Shake<Orbit>",
    )?;
    verify_slot_copy::<Shake<Frame>>(
        Shake::new::<Trauma>(mk_frame(), hero, |t| t.0, 3),
        &w,
        size,
        erase_type,
        "Shake<Frame>",
    )?;
    verify_slot_copy::<Shake<Blend>>(
        Shake::new::<Trauma>(mk_blend(), hero, |t| t.0, 4),
        &w,
        size,
        erase_type,
        "Shake<Blend>",
    )?;
    verify_slot_copy::<Shake<Director>>(
        Shake::new::<Trauma>(mk_dir(), hero, |t| t.0, 5),
        &w,
        size,
        erase_type,
        "Shake<Director>",
    )?;
    verify_slot_copy::<Shake<Box<dyn Rig>>>(
        Shake::new::<Trauma>(Box::new(mk_follow()) as Box<dyn Rig>, hero, |t| t.0, 6),
        &w,
        size,
        erase_type,
        "Shake<Box<dyn Rig>>",
    )?;
    verify_slot_copy::<Box<dyn Rig>>(Box::new(mk_follow()), &w, size, erase_type, "Box<dyn Rig>")?;
    Ok(())
}

#[test]
fn check_r2_6_every_rig_copy_downcasts_to_own_type() {
    check_every_rig_downcasts(false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_r2_6_erased_clone_loses_type_refused() {
    refused(check_every_rig_downcasts(true), "lost its concrete type");
}
