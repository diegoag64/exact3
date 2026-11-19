use super::harness::*;
use exact_engine_api::*;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Seed {
    None,
    Session,
    Retired,
    Duplicate,
    State,
    Scene,
    Inline,
}
#[derive(Clone, Copy, Debug)]
enum Case {
    Session,
    Superseded,
    Owner,
    Duplicate,
}

fn check<E: Inspect>(
    make: impl Fn(u64) -> E,
    calls: impl Fn(&mut E) -> Vec<E::Capability>,
    reply: impl Fn(u8) -> Reply,
    case: Case,
    seed: Seed,
) -> Result<(), String> {
    let mut a = Drive::new(make(7));
    let first = calls(&mut a.e).remove(0);
    let mut other = Drive::new(make(8));
    let foreign = calls(&mut other.e).remove(0);
    // A colliding ticket must not provide authority across sessions.
    assert_eq!(E::info(&first).ticket, E::info(&foreign).ticket);
    assert_ne!(E::info(&first).session, E::info(&foreign).session);
    let mut replacement = None;
    let capability = match case {
        Case::Session => {
            if seed == Seed::Session {
                first.clone()
            } else {
                foreign
            }
        }
        Case::Superseded => {
            assert_eq!(press(&mut a.e, "change"), Verdict::Accepted);
            replacement = Some(calls(&mut a.e).remove(0));
            first.clone()
        }
        Case::Owner => {
            assert_eq!(press(&mut a.e, "hide"), Verdict::Accepted);
            first.clone()
        }
        Case::Duplicate => {
            assert_eq!(a.e.deliver(&first, reply(2)), Verdict::Accepted);
            a.capture();
            first.clone()
        }
    };
    let before = a.capture();
    let verdict = if seed == Seed::Retired {
        a.e.deliver(replacement.as_ref().unwrap(), reply(9))
    } else {
        a.e.deliver(&capability, reply(9))
    };
    if seed == Seed::State {
        assert_eq!(press(&mut a.e, "add"), Verdict::Accepted);
    }
    if seed == Seed::Scene {
        assert_eq!(
            a.e.resize(Viewport {
                width: 700.,
                height: 900.,
                font: 20.
            }),
            Verdict::Accepted
        );
    }
    let verdict = if seed == Seed::Duplicate {
        Verdict::Accepted
    } else {
        verdict
    };
    let after = a.capture();
    unchanged(&before, &after, verdict)?;
    assert_eq!(
        verdict,
        match case {
            Case::Session => Verdict::WrongSession,
            Case::Superseded | Case::Owner => Verdict::Cancelled,
            Case::Duplicate => Verdict::Consumed,
        }
    );
    // A door refusal does not spend a valid capability belonging to this session.
    if matches!(case, Case::Session) {
        assert_eq!(a.e.deliver(&first, reply(3)), Verdict::Accepted);
        assert!(a.capture().scene.header.revision > after.scene.header.revision);
    }
    a.usable();
    Ok(())
}
fn http<E: Engine>(e: &mut E) -> Vec<E::Capability> {
    e.take_work().into_iter().map(|w| w.capability).collect()
}
fn app_calls<E: Calls>(e: &mut E) -> Vec<E::Capability> {
    e.take_calls().into_iter().map(|w| w.capability).collect()
}
fn called(value: u8) -> Reply {
    Reply::Called(Ok(exact_plan::Value::record(vec![
        exact_plan::Value::Number(value as f64),
    ])
    .to_bytes()))
}

pub fn matrix() -> Vec<String> {
    let mut ran = vec![];
    for case in [
        Case::Session,
        Case::Superseded,
        Case::Owner,
        Case::Duplicate,
    ] {
        check(|s| interim(SOURCE, s), http, response, case, Seed::None).unwrap();
        check(|s| shell(SOURCE, s), http, response, case, Seed::None).unwrap();
        check(|s| calling(SOURCE, s), app_calls, called, case, Seed::None).unwrap();
        ran.push(format!(
            "reply {case:?}: interim HTTP, shell HTTP, interim app call"
        ));
    }
    ran
}
#[test]
pub(super) fn reply_identity_matrix() {
    for line in matrix() {
        println!("{line}");
    }
}

#[test]
fn seeded_reply_admission_and_state_or_scene_writes_are_refused() {
    for (case, seed) in [
        (Case::Session, Seed::Session),
        (Case::Superseded, Seed::Retired),
        (Case::Duplicate, Seed::Duplicate),
        (Case::Session, Seed::State),
        (Case::Session, Seed::Scene),
    ] {
        assert!(
            check(|s| interim(SOURCE, s), http, response, case, seed).is_err(),
            "interim {case:?}/{seed:?}"
        );
        assert!(
            check(|s| shell(SOURCE, s), http, response, case, seed).is_err(),
            "shell {case:?}/{seed:?}"
        );
        assert!(
            check(|s| calling(SOURCE, s), app_calls, called, case, seed).is_err(),
            "call {case:?}/{seed:?}"
        );
    }
}

fn issuing<E: Inspect>(
    e: E,
    calls: impl Fn(&mut E) -> Vec<E::Capability>,
    reply: impl Fn(u8) -> Reply,
    seed: Seed,
) -> Result<(), String> {
    let mut d = Drive::new(e);
    let work = calls(&mut d.e);
    assert_eq!(work.len(), 1);
    if seed == Seed::Inline {
        d.e.deliver(&work[0], reply(9));
    }
    let turns = d.e.turns(0);
    if turns.len() != 1 || turns.iter().any(|t| matches!(t.cause, Cause::Deliver(_))) {
        return Err("a reply ran before the issuing call returned to the carrier".into());
    }
    let before = d.capture();
    assert_eq!(d.e.deliver(&work[0], reply(9)), Verdict::Accepted);
    assert!(d.capture().scene.header.revision > before.scene.header.revision);
    Ok(())
}
#[test]
pub(super) fn issuing_exposes_work_and_never_runs_a_reply_inline() {
    issuing(interim(SOURCE, 7), http, response, Seed::None).unwrap();
    issuing(shell(SOURCE, 7), http, response, Seed::None).unwrap();
    issuing(calling(SOURCE, 7), app_calls, called, Seed::None).unwrap();
    assert!(issuing(interim(SOURCE, 7), http, response, Seed::Inline).is_err());
    assert!(issuing(shell(SOURCE, 7), http, response, Seed::Inline).is_err());
    assert!(issuing(calling(SOURCE, 7), app_calls, called, Seed::Inline).is_err());
}

#[test]
fn completion_failed_replies_use_the_same_admission_policy() {
    let failed = |n| Reply::Failed {
        kind: FailureKind::Network,
        message: format!("transport {n}"),
    };
    let failed_call = |n| {
        Reply::Called(Err(CallFailure {
            kind: CallFailureKind::Unavailable,
            message: format!("call {n}"),
        }))
    };
    for case in [
        Case::Session,
        Case::Superseded,
        Case::Owner,
        Case::Duplicate,
    ] {
        check(|s| interim(SOURCE, s), http, failed, case, Seed::None).unwrap();
        check(|s| shell(SOURCE, s), http, failed, case, Seed::None).unwrap();
        check(
            |s| calling(SOURCE, s),
            app_calls,
            failed_call,
            case,
            Seed::None,
        )
        .unwrap();
    }
}

#[cfg(exact_canvas_draw)]
pub fn draws_cannot_answer_http() {
    fn check<E: Inspect>(engine: E) {
        let mut drive = Drive::new(engine);
        let capability = http(&mut drive.e).pop().unwrap();
        let reply = Reply::Drawn(Ok(DrawList {
            lists: vec![],
            wants_frame: false,
        }));
        assert_eq!(drive.e.deliver(&capability, reply), Verdict::CommitRefused);
        drive.usable();
    }
    check(interim(SOURCE, 7));
    check(shell(SOURCE, 7));
}

#[cfg(exact_canvas_draw)]
pub fn draw_identity_matrix() {
    use exact_engine_interim::{Calling, Declared, Drawing, Interim, DEFAULT_VIEWPORT};
    const SOURCE: &str = include_str!("drawing.contract");
    let make = |session| {
        let bytes = contract::compile(SOURCE).unwrap().encode();
        let core = Calling::<Declared>::new(
            &bytes,
            session,
            Box::new(Fixed),
            DEFAULT_VIEWPORT,
            Interim::required_links(&bytes).unwrap(),
        )
        .unwrap();
        let mut e = Drawing::new(
            core,
            DrawSession::new(session).advance(),
            &["rectangle"],
            2.,
        )
        .unwrap();
        e.open("/").unwrap();
        e
    };
    let reply = || {
        Reply::Drawn(Ok(DrawList {
            lists: vec![],
            wants_frame: false,
        }))
    };
    let mut e = make(7);
    let a = e.take_draws().unwrap().remove(0);
    let foreign = make(8).take_draws().unwrap().remove(0);
    assert_eq!(a.identity.version, foreign.identity.version);
    assert_eq!(
        e.deliver(&foreign.capability, reply()),
        Verdict::WrongSession
    );
    assert_eq!(press(&mut e, "bump"), Verdict::Accepted);
    assert_eq!(e.deliver(&a.capability, reply()), Verdict::StaleGeneration);
    let b = e.take_draws().unwrap().remove(0);
    assert_eq!(press(&mut e, "hide"), Verdict::Accepted);
    assert_eq!(e.deliver(&b.capability, reply()), Verdict::OwnerGone);
    assert!(e
        .take_canvas_revision()
        .unwrap()
        .unwrap()
        .drawings
        .is_empty());
}
