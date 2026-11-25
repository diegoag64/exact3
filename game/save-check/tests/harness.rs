#![cfg(debug_assertions)]
use exact_game_core::{
    data::{migrate, LoadReport, MigrationFault, RecordChange},
    *,
};
use exact_game_save_check::{check, Fixture};
const OLD: Identity = Identity {
    logic: 51,
    content: 1,
};
const NOW: Identity = Identity {
    logic: 52,
    content: 1,
};
struct Build<const FAULT: u8>;
impl<const F: u8> Game for Build<F> {
    type Args = u32;
    fn registration() -> Registration {
        let steps = if F == 2 {
            vec![]
        } else {
            vec![migrate::<u32, u32>(|v| Some(v + 1))]
        };
        let r = Registration::new().continues(NOW, OLD, steps);
        match F {
            1 => r.migration_seeded(MigrationFault::OrdinaryOnly),
            2 => r.migration_seeded(MigrationFault::KeepIdentity),
            _ => r,
        }
    }
    fn setup(_: &mut World, _: &u32) {}
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}
fn accepts<const F: u8>() -> Result<(), String> {
    let save = Sim::new::<Build<0>>(7, 0, OLD).unwrap().save();
    let changed = u64::from(F != 2);
    let expected = Sim::new::<Build<0>>(7 + changed as u32, 0, NOW).unwrap();
    check::<Build<F>>(
        &[Fixture {
            save: &save,
            report: LoadReport {
                records: vec![RecordChange {
                    id: 0,
                    visited: 1,
                    migrated: changed,
                    changed,
                    ..Default::default()
                }],
                fields: vec![],
            },
            drive: |_| {},
            hash: expected.hash(),
        }],
        None,
    )
}
#[test]
fn ordinary_and_reported_loads_agree() {
    accepts::<0>().unwrap();
}
#[test]
fn seeded_ordinary_only_fault_is_refused() {
    assert!(accepts::<1>().unwrap_err().contains("ordinary"));
}
#[test]
fn seeded_identity_retained_without_steps_is_refused() {
    assert!(accepts::<2>().unwrap_err().contains("identity"));
}
