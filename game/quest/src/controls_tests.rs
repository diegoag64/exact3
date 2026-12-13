use super::*;

fn held() -> XrController {
    XrController {
        active: true,
        tracked: true,
        trigger: 1.,
        squeeze: 1.,
        buttons: XrButton::Trigger.bit() | XrButton::Squeeze.bit(),
        ..Default::default()
    }
}

#[test]
fn missing_pose_releases_once_and_requires_a_real_up_sample() {
    for (active, elapsed) in [(true, 100_000_000), (false, 1)] {
        let mut gate = Buttons::default();
        let mut lost = XrController { active, ..held() };
        missing_pose(&mut lost, held(), &mut Some(0), elapsed);
        gate.filter(0, &mut lost, 0);
        let mut other = held();
        gate.filter(1, &mut other, u32::MAX);
        assert_eq!(other, held());
        for _ in 0..2 {
            let mut back = held();
            gate.filter(0, &mut back, u32::MAX);
            assert_eq!((back.buttons, back.trigger, back.squeeze), (0, 0., 0.));
        }
        // A missing action is not proof of release.
        let mut neutral = XrController {
            active: true,
            tracked: true,
            ..Default::default()
        };
        gate.filter(0, &mut neutral, XrButton::Trigger.bit());
        let mut partial = held();
        gate.filter(0, &mut partial, u32::MAX);
        assert_eq!(partial.buttons, XrButton::Trigger.bit());
        assert_eq!((partial.trigger, partial.squeeze), (1., 0.));
        gate.filter(0, &mut neutral, u32::MAX);
        let mut fresh = held();
        gate.filter(0, &mut fresh, u32::MAX);
        assert_eq!(fresh, held());
    }
}

#[test]
fn a_short_gap_preserves_holds_but_focus_loss_cancels_both_hands() {
    let mut gate = Buttons::default();
    let mut brief = held();
    missing_pose(&mut brief, held(), &mut Some(0), 99_999_999);
    let observed = brief.buttons;
    gate.filter(0, &mut brief, observed);
    assert_eq!(brief, held());
    gate.interrupt();
    for i in 0..2 {
        let mut back = held();
        gate.filter(i, &mut back, u32::MAX);
        assert_eq!(back.buttons, 0);
    }
}
