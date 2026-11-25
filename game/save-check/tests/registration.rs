use exact_game_core::*;

const OLD: Identity = Identity {
    logic: 1,
    content: 1,
};
const MID: Identity = Identity {
    logic: 2,
    content: 1,
};
const NOW: Identity = Identity {
    logic: 3,
    content: 1,
};

struct Build<const CASE: u8>;
impl<const C: u8> Game for Build<C> {
    type Args = ();
    fn registration() -> Registration {
        let r = Registration::new().continues(NOW, OLD, vec![]);
        match C {
            0 => r.continues(NOW, OLD, vec![]),
            1 => Registration::new().continues(NOW, NOW, vec![]),
            2 => r.continues(MID, Identity::default(), vec![]),
            3 => r.continues(OLD, MID, vec![]),
            4 => Registration::new()
                .continues(OLD, MID, vec![])
                .continues(NOW, OLD, vec![]),
            _ => r,
        }
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}

fn refusal(run: impl FnOnce() -> Result<Sim, SimError> + std::panic::UnwindSafe) -> bool {
    matches!(std::panic::catch_unwind(run), Ok(Err(SimError::InitialContent(error)))
        if error.data.code == "E0138" && error.data.arguments.len() == 6
            && error.to_string().contains("identity") && error.to_string().contains("list"))
}

#[test]
fn duplicate_continuation_is_a_refusal() {
    assert!(refusal(|| Sim::new::<Build<0>>((), 0, NOW)));
}
#[test]
fn self_continuation_is_a_refusal() {
    assert!(refusal(|| Sim::new::<Build<1>>((), 0, NOW)));
}
#[test]
fn inconsistent_destinations_are_a_refusal() {
    assert!(refusal(|| Sim::new::<Build<2>>((), 0, NOW)));
}
#[test]
fn chained_lists_are_refused_in_either_order() {
    assert!(refusal(|| Sim::new::<Build<3>>((), 0, NOW)));
    assert!(refusal(|| Sim::new::<Build<4>>((), 0, NOW)));
}
#[test]
#[cfg(debug_assertions)]
fn seeded_registration_panic_is_refused() {
    assert!(!refusal(|| panic!("invalid continuation registration")));
}

struct Direct;
impl Game for Direct {
    type Args = u32;
    fn registration() -> Registration {
        use data::migrate;
        Registration::new()
            .continues(
                NOW,
                OLD,
                vec![
                    migrate::<u32, u32>(|v| Some(v * 60)),
                    migrate::<u32, u32>(|v| Some(v * 1000)),
                ],
            )
            .continues(NOW, MID, vec![migrate::<u32, u32>(|v| Some(v * 1000))])
    }
    fn setup(_: &mut World, _: &u32) {}
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}
#[test]
fn two_releases_have_complete_direct_routes_even_when_shapes_match() {
    for (identity, value) in [(OLD, 2), (MID, 120)] {
        let save = Sim::new::<Direct>(value, 0, identity).unwrap().save();
        let sim = Sim::load::<Direct>(&save).unwrap();
        let args = Sim::inspect(&sim.save()).unwrap().arguments;
        assert_eq!(data::decode::<u32>(&args).unwrap(), 120_000);
        assert_eq!(Sim::identity_of(&sim.save()).unwrap(), NOW);
    }
}
