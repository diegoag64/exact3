use super::*;
use crate::{components, Game, Identity, Input, Sim, World};
#[derive(Clone, Copy, crate::Data)]
struct Value(u32);
components! { resources: [Value], }
impl PagedResource for Value {
    fn paged_hash(&self, _: bool) -> u64 {
        u64::from(self.0)
    }
    fn paged_difference(&self, _: &Self) -> Option<PagedDifference> {
        None
    }
}
struct Registered<const INVALID: u8, const SKIP: bool>;
impl<const INVALID: u8, const SKIP: bool> Game for Registered<INVALID, SKIP> {
    type Args = ();
    fn registration() -> Registration {
        let mut r = Registration::new().paged::<Value>();
        if INVALID != 1 {
            r = r.list(list());
        }
        if INVALID == 2 {
            r = r.paged::<Value>();
        }
        if INVALID == 3 {
            r = r.computed::<Value, ()>(|_| Value(0));
        }
        if SKIP {
            r.paged[0].3 = |_| Ok(());
        }
        r
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
fn check<const INVALID: u8, const SKIP: bool>() {
    let result = Sim::new::<Registered<INVALID, SKIP>>((), 0, Identity::default());
    assert_eq!(result.is_err(), INVALID != 0);
}
#[test]
fn optional_validator_accepts_one_listed_resource_and_refuses_invalid_declarations() {
    check::<0, false>();
    check::<1, false>();
    check::<2, false>();
    check::<3, false>();
}
#[test]
#[cfg(debug_assertions)]
fn seeded_missing_paged_validation_is_refused() {
    assert!(std::panic::catch_unwind(check::<1, true>).is_err());
    assert!(std::panic::catch_unwind(check::<2, true>).is_err());
    assert!(std::panic::catch_unwind(check::<3, true>).is_err());
}
