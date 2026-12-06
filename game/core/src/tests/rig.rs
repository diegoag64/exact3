//! Hook mutations use the same view, advance and rollback paths as acceptance.
const TAPED: bool = false;
include!("../../tests/rig/rig.rs");

#[derive(Clone, Copy, PartialEq)]
pub enum Fault {
    ForgetShot,
    RetryCut,
    PrematureAttach,
    PresentedOnly,
    Reinstall,
    DropHand,
    DropCut,
    DropMoving,
    ForgetTick,
    ForgetType,
    DoubleStep,
    LateAttach,
    PauseOrder,
    StaleGeneration,
    UncheckedKeep,
    FirstInstallCut,
    RepeatHand,
    Unstamped,
    UnstampedPutBack,
    OverCut,
    UncheckedLens,
    UncheckedTransfer,
}

fn check(fault: Option<Fault>, behavior: Fault) {
    let (mut s, mut v) = scene(Mode {
        rig: true,
        ..Mode::default()
    });
    v.fault = fault;
    s.hold_confirmation();
    let mut installs = 0;
    if behavior == Fault::Reinstall {
        v.tick().rig(|| {
            installs += 1;
            Counter::default()
        });
    }
    advance(&mut s, &mut v, 0);
    match behavior {
        Fault::PresentedOnly | Fault::DoubleStep => {
            // Bound: one initial step plus N ticks, independent of presentation.
            for n in [8, 64] {
                let before = v.tick().rig(Counter::default).0;
                advance(&mut s, &mut v, n);
                assert_eq!(
                    v.tick().rig(Counter::default).0 - before,
                    n,
                    "one rig step per tick"
                );
            }
        }
        Fault::Reinstall => {
            for _ in 0..8 {
                v.tick().rig(|| {
                    installs += 1;
                    Counter::default()
                });
                advance(&mut s, &mut v, 1);
            }
            assert_eq!(installs, 1, "installed type keeps its rig");
            assert_eq!(v.camera().unwrap().0, &camera(9.));
        }
        Fault::DropHand => {
            s.edit(|w| w.resource_mut::<Mode>().hand = true);
            advance(&mut s, &mut v, 1);
            assert_eq!(v.camera().unwrap().0, &camera(90.), "hand camera wins");
        }
        Fault::DropCut => {
            s.step(1);
            let mut tick = v.tick();
            tick.camera(camera(40.));
            tick.cut_camera();
            tick.finish(&s.world(), &Settings::default(), true);
            assert!(v.camera().unwrap().1.is_none(), "cut clears earlier camera");
        }
        Fault::DropMoving => assert!(v.rig_moving(), "pending rig motion wakes view"),
        Fault::ForgetTick | Fault::ForgetType => {
            advance(&mut s, &mut v, 100);
            let world = s.checkpoint();
            let kept = v.keep();
            advance(&mut s, &mut v, 8);
            let expected = *v.camera().unwrap().0;
            s.restore(&world).unwrap();
            v.put_back(&s, kept).unwrap();
            s.view(&mut v, &Settings::default());
            advance(&mut s, &mut v, 8);
            assert_eq!(
                *v.camera().unwrap().0,
                expected,
                "rollback keeps type and tick"
            );
        }
        _ => unreachable!(),
    }
}

macro_rules! seed {
    ($test:ident, $fault:ident, $why:literal) => {
        #[test]
        fn $test() {
            check(None, Fault::$fault);
            let error = std::panic::catch_unwind(|| check(Some(Fault::$fault), Fault::$fault))
                .expect_err("seed passed");
            let text = error
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| error.downcast_ref::<&str>().copied())
                .unwrap();
            assert!(text.contains($why), "unexpected refusal: {text}");
        }
    };
}
seed!(
    seeded_presented_only_steps_are_refused,
    PresentedOnly,
    "one rig step per tick"
);
seed!(
    seeded_reinstallation_is_refused,
    Reinstall,
    "installed type keeps its rig"
);
seed!(
    seeded_hand_camera_loss_is_refused,
    DropHand,
    "hand camera wins"
);
seed!(
    seeded_interpolated_cut_is_refused,
    DropCut,
    "cut clears earlier camera"
);
seed!(
    seeded_motion_loss_is_refused,
    DropMoving,
    "pending rig motion wakes view"
);
seed!(
    seeded_restore_tick_loss_is_refused,
    ForgetTick,
    "rollback keeps type and tick"
);
seed!(
    seeded_restore_type_loss_is_refused,
    ForgetType,
    "rollback keeps type and tick"
);
seed!(
    seeded_excess_work_is_refused,
    DoubleStep,
    "one rig step per tick"
);

mod fixes {
    const TAPED: bool = false;
    include!("../../tests/rig/rig_fixes.rs");
    use super::Fault;
    fn refused(fault: Fault, check: impl Fn(&dyn Fn(&mut View))) {
        check(&|_| {});
        assert!(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(
                &|v| v.fault = Some(fault)
            )))
            .is_err(),
            "seed passed"
        );
    }
    #[test]
    fn seeded_unstamped_configuration_is_refused() {
        refused(Fault::Unstamped, |f| future_configuration(f, 0));
        for mode in 1..4 {
            refused(Fault::UncheckedKeep, |f| future_configuration(f, mode));
        }
        refused(Fault::UnstampedPutBack, |f| future_configuration(f, 4));
    }
    #[test]
    fn seeded_same_state_cut_is_refused() {
        refused(Fault::OverCut, |f| immediate_restore(f));
    }
    #[test]
    fn seeded_late_attachment_is_refused() {
        refused(Fault::LateAttach, |f| first_batch(f));
    }
    #[test]
    fn seeded_pause_order_is_refused() {
        refused(Fault::PauseOrder, |f| early_pause(f));
    }
    #[test]
    fn seeded_stale_generation_is_refused() {
        refused(Fault::StaleGeneration, |f| restore_cut(f));
    }
    #[test]
    fn seeded_unchecked_keep_is_refused() {
        for k in 0..3 {
            refused(Fault::UncheckedKeep, |f| wrong_keep(f, k));
        }
    }
    #[test]
    fn seeded_abandoned_branch_transfer_is_refused() {
        refused(Fault::UncheckedTransfer, |f| abandoned_branch_transfer(f));
    }
    #[test]
    fn seeded_first_install_cut_is_refused() {
        refused(Fault::FirstInstallCut, |f| first_install(f));
    }
    #[test]
    fn seeded_repeated_hand_loss_is_refused() {
        refused(Fault::RepeatHand, |f| repeated_hand(f));
    }
    #[test]
    fn seeded_nonfinite_shift_is_refused() {
        let check = |skip| {
            assert!(
                std::panic::catch_unwind(|| {
                    if skip {
                        Lens::orthographic(10.).shifted::<true>(math::Vec2::new(f32::NAN, 0.));
                    } else {
                        Lens::orthographic(10.).with_shift(math::Vec2::new(f32::NAN, 0.));
                    }
                })
                .is_err(),
                "nonfinite shift accepted"
            );
        };
        check(false);
        assert!(std::panic::catch_unwind(|| check(true)).is_err());
    }
}

mod lens_validation {
    include!("../../tests/lens_validation.rs");
    #[test]
    fn seeded_unchecked_publication_is_refused() {
        for path in [2, 3] {
            check(|_| {}, path);
            let result = std::panic::catch_unwind(|| {
                check(|v| v.fault = Some(super::Fault::UncheckedLens), path)
            });
            assert!(result.is_err());
        }
    }
}

mod taped_fixes {
    const TAPED: bool = true;
    include!("../../tests/rig/rig_fixes.rs");
    #[test]
    fn seeded_taped_pause_order_is_refused() {
        early_pause(|_| {});
        let refusal =
            std::panic::catch_unwind(|| early_pause(|v| v.fault = Some(super::Fault::PauseOrder)));
        assert!(refusal.is_err(), "the rig stepped before its view update");
    }
}
