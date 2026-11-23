use super::*;
fn acceptance(fault: u8) -> bool {
    let mut life = Lifecycle::new(9);
    life.fault = fault;
    life.apply(Event::Attach(
        Size {
            width: 1,
            height: 1,
        },
        Scalar::new(1.),
    ))
    .unwrap();
    for e in [Event::Hide, Event::Interrupt, Event::Restore] {
        life.apply(e).unwrap();
    }
    let hidden = !life.may_submit();
    life.apply(Event::Lose).unwrap();
    life.apply(Event::Recover).unwrap();
    hidden && life.generation() == 10 && !life.may_submit()
}
#[test]
fn overlapping_reasons_and_recovery_hold() {
    assert!(acceptance(0));
}
#[test]
fn seeded_restore_clears_hidden() {
    assert!(!acceptance(1));
}
#[test]
fn seeded_recovery_reuses_generation() {
    assert!(!acceptance(2));
}
