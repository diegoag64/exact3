use exact_game_core::{data::migrate, *};
use exact_game_session::{Origin, Session};
const OLD: Identity = Identity {
    logic: 1,
    content: 4,
};
const NOW: Identity = Identity {
    logic: 2,
    content: 4,
};
#[derive(Clone, Copy, Data)]
struct Value(u32);
components! { saved: [Value] }
struct Build<const CURRENT: bool>;
impl<const C: bool> Game for Build<C> {
    type Args = ();
    fn registration() -> Registration {
        let r = Registration::new().list(list());
        if C {
            r.continues(
                NOW,
                OLD,
                vec![migrate::<Value, Value>(|Value(v)| Some(Value(v + 1)))],
            )
        } else {
            r
        }
    }
    fn setup(w: &mut World, _: &()) {
        w.spawn(Value(7));
    }
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
#[test]
fn session_accepts_a_listed_identity_and_leaves_an_unknown_save_out() {
    let save = Sim::new::<Build<false>>((), 3, OLD).unwrap().save();
    let mut session = Session::new(1, 0);
    session
        .make(|| Ok(Origin::of::<Build<true>>(NOW, data::encode(&()), 3, |_| {})))
        .unwrap();
    session.load(&save).unwrap();
    let current = session.save().unwrap();
    assert_eq!(Sim::identity_of(&current).unwrap(), NOW);
    let sim = Sim::load::<Build<true>>(&current).unwrap();
    assert_eq!(sim.world().query::<&Value>().iter().next().unwrap().1 .0, 8);
    let unknown = Sim::new::<Build<false>>((), 3, Identity::default())
        .unwrap()
        .save();
    assert!(session.load(&unknown).is_err());
    assert_eq!(session.save().unwrap(), current);
}

struct Invalid;
impl Game for Invalid {
    type Args = ();
    fn registration() -> Registration {
        Registration::new()
            .continues(NOW, OLD, vec![])
            .continues(NOW, OLD, vec![])
    }
    fn setup(_: &mut World, _: &()) {}
    fn tick(_: &mut World, _: &Input, _: &()) {}
}
#[test]
fn invalid_continuations_leave_the_session_usable() {
    let mut session = Session::new(1, 0);
    assert!(session
        .make(|| Ok(Origin::of::<Invalid>(NOW, data::encode(&()), 3, |_| {})))
        .is_err());
    session
        .make(|| Ok(Origin::of::<Build<true>>(NOW, data::encode(&()), 3, |_| {})))
        .unwrap();
    assert_eq!(Sim::identity_of(&session.save().unwrap()).unwrap(), NOW);
}
