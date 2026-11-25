//! A game's code runs inside the session's guard on every exported path: an
//! inspection that panics poisons the session, the call returns its message, and
//! every operational export after it refuses as poisoned.
use exact_game_core::{data, Game, Identity, Input, Registration, Sim, World};
use exact_game_web::{Renderer, Session, WebGame};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// A game whose inspection panics; its world is otherwise idle.
pub struct Inspected;
impl Game for Inspected {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &u32) {}
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}
impl WebGame for Inspected {
    fn producers(_: &mut Renderer) {}
    fn identity() -> Identity {
        Identity {
            logic: 0x6775_6172_6401,
            content: 0,
        }
    }
    fn inspect(_: &Sim) -> String {
        panic!("an inspection that panics")
    }
}
exact_game_web::export!(Inspected);
exact_game_web_store::export!();

/// A game whose identity panics: making its world is a call into it.
pub struct Unnamed;
impl Game for Unnamed {
    type Args = u32;
    fn registration() -> Registration {
        Registration::new()
    }
    fn setup(_: &mut World, _: &u32) {}
    fn tick(_: &mut World, _: &Input, _: &u32) {}
}
impl WebGame for Unnamed {
    fn producers(_: &mut Renderer) {}
    fn identity() -> Identity {
        panic!("an identity that panics")
    }
}

const POISONED: &str = "E0001";

fn made() -> &'static mut Session {
    let s = unsafe { &mut *session_new(1, 0) };
    s.bytes = data::encode(&0u32);
    s.bytes.extend(7u64.to_le_bytes());
    assert_eq!(make(s), 0, "{}", s.message);
    assert_eq!(attach(s, 0, 32.0, 32.0, 1.0), 0, "{}", s.message);
    s
}

/// The exported state, then every operational export: what each returned. A
/// panic that unwinds into an export aborts the process, so the seed, which lets
/// it unwind, reads the state through the shell's method the export calls.
fn inspected(seeded: bool) -> Result<(), String> {
    let s = made();
    #[cfg(debug_assertions)]
    {
        s.shared().seed = seeded.then_some(exact_game_session::Seed::Unguarded);
    }
    let first = match seeded {
        true => catch_unwind(AssertUnwindSafe(|| s.state())),
        false => Ok(state(s)),
    };
    let first = first.map_err(|_| "the inspection's panic unwound out of the shell")?;
    if first != 2 || !s.message.contains("an inspection that panics") {
        return Err(format!("state returned {first}: {} {}", s.code, s.message));
    }
    s.bytes = vec![0; 8];
    type Export = (&'static str, fn(&mut Session) -> u32);
    let calls: [Export; 17] = [
        ("make", |s| make(s)),
        ("load", |s| load(s)),
        ("resume_live", |s| resume_live(s)),
        ("allocate", |s| u32::from(!allocate(s, 4).is_null()) * 3),
        ("attach", |s| attach(s, 1, 8.0, 8.0, 1.0)),
        ("resize", |s| resize(s, 0, 16.0, 16.0, 1.0)),
        ("detach", |s| detach(s, 0)),
        ("input", |s| input(s)),
        ("advance", |s| advance(s, 1)),
        ("live", |s| live(s, 1000.0)),
        ("clock", |s| clock(s, 3)),
        ("frame", |s| frame(s, 0, 1.0)),
        ("report", |s| report(s, 0, 1.0)),
        ("hash", |s| hash(s)),
        ("save", |s| save(s)),
        ("state", |s| state(s)),
        ("rebuild", |s| rebuild(s, 2)),
    ];
    for (name, call) in calls {
        let code = call(s);
        // A refused allocation returns null and leaves the poisoned code.
        let refused = if name == "allocate" {
            code == 0
        } else {
            code == 2
        };
        if !refused || s.code != POISONED || !panicked(s) {
            return Err(format!(
                "{name} after the panic returned {code}: {}",
                s.code
            ));
        }
    }
    if !output(s).is_null() || next_tick(s) != u64::MAX {
        return Err("a poisoned session still hands out its output".into());
    }
    Ok(())
}

#[test]
fn an_inspection_that_panics_poisons_the_session_and_every_export_refuses() {
    inspected(false).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_inspection_outside_the_guard_is_refused() {
    let error = inspected(true).expect_err("the seeded failure was not refused");
    assert!(error.contains("unwound out of the shell"), "{error}");
}

#[test]
fn an_identity_that_panics_poisons_the_making() {
    let mut s = Session::new(1, 0);
    s.bytes = data::encode(&0u32);
    s.bytes.extend(7u64.to_le_bytes());
    let code = catch_unwind(AssertUnwindSafe(|| s.make::<Unnamed>()));
    let code = code.expect("the identity's panic unwound out of make");
    assert_eq!(code, 2, "{}", s.message);
    assert!(
        s.message.contains("an identity that panics"),
        "{}",
        s.message
    );
    assert_eq!(s.advance(1), 2);
}
