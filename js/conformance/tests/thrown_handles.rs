//! Thrown values from one delivery stay readable until release or the next turn.
use exact_js_conformance::{module, LocalHost};
use exact_js_syntax::Mode;
use exact_js_vm::Realm;
use exact_js_vm_api::{
    CallOutcome, Failure, JsRealm, LimitKind, Limits, Shape, Thrown, ThrownHandle, Value,
};

const SOURCE: &str = "
    let long = '';
    export function grow(n) { long = 'x'.repeat(n); return long.length }
    export function throwLong() { throw long }
    export function fail(kind) {
        if (kind === 0) throw 'ab';
        if (kind === 1) throw 42;
        if (kind === 2) throw {answer: 7, 0: 'q'};
        if (kind === 3) { const e = new RangeError('r'); e.answer = 7; throw e; }
        throw undefined;
    }
    let resume;
    const ready = new Promise(done => { resume = done });
    export async function waiting(kind) { await ready; fail(kind) }
    export function settle() { resume() }
    export function abort() { while (true) {} }
";

fn throws(realm: &mut Realm, kind: usize, count: usize) -> Vec<ThrownHandle> {
    for _ in 0..count {
        assert!(matches!(
            realm.start_call(
                "waiting",
                &[Value::Number(kind as f64)],
                &[Shape::Number],
                &Shape::Unit,
                &mut LocalHost
            ),
            CallOutcome::Pending(_)
        ));
    }
    assert_eq!(
        realm.start_call("settle", &[], &[], &Shape::Unit, &mut LocalHost),
        CallOutcome::Settled(Ok(Value::Unit))
    );
    let turn = realm.step_task(&mut LocalHost);
    assert_eq!(turn.settled.len(), count);
    turn.settled
        .into_iter()
        .map(|(_, result)| match result {
            Err(Failure::Thrown(Thrown {
                handle: Some(h), ..
            })) => h,
            other => panic!("kind {kind}: {other:?}"),
        })
        .collect()
}

/// What a host reads from a handle to a value of `kind`.
fn read(realm: &mut Realm, kind: usize, handle: &ThrownHandle) -> Option<Value> {
    let (property, shape) = match kind {
        0 => (Some("0"), Shape::String),
        1 => (None, Shape::Number),
        2 => (Some("0"), Shape::String),
        3 => (Some("answer"), Shape::Number),
        _ => (None, Shape::Unit),
    };
    realm.read_thrown(handle, property, &shape).unwrap()
}

#[test]
fn seeded_a_thrown_value_stays_readable_in_every_lifetime_order() {
    let expected = [
        Some(Value::str("a")),
        Some(Value::Number(42.)),
        Some(Value::str("q")),
        Some(Value::Number(7.)),
        Some(Value::Unit),
    ];
    let mut sequences = 0;
    for kind in 0..5 {
        for copies in [1, 3] {
            // Orders of the four lifetime events after the throws.
            for order in [[0, 1, 2, 3], [1, 0, 3, 2], [2, 3, 0, 1], [3, 2, 1, 0]] {
                let mut realm = module(SOURCE, Mode::Module, Limits::default()).unwrap();
                let handles = throws(&mut realm, kind, copies);
                let mut released = vec![false; copies];
                let mut retired = false;
                for step in order {
                    match step {
                        0 => {
                            // A snapshot is refused while a handle is held.
                            assert_eq!(realm.snapshot().is_ok(), released.iter().all(|&r| r));
                        }
                        1 => {
                            for (h, r) in handles.iter().zip(&mut released).skip(1) {
                                realm.release_thrown(h).ok();
                                *r = true;
                            }
                        }
                        2 => {
                            if let Ok(snapshot) = realm.snapshot() {
                                let mut fork = Realm::fork(&snapshot).unwrap();
                                assert!(fork.read_thrown(&handles[0], None, &Shape::Unit).is_err());
                            }
                        }
                        _ => {
                            if !retired && copies == 3 {
                                let outcome = realm.start_call(
                                    "abort",
                                    &[],
                                    &[],
                                    &Shape::Unit,
                                    &mut LocalHost,
                                );
                                assert_eq!(
                                    outcome,
                                    CallOutcome::Settled(Err(Failure::Limit(LimitKind::Fuel)))
                                );
                                retired = true;
                            }
                        }
                    }
                    if retired {
                        assert!(realm.read_thrown(&handles[0], None, &Shape::Unit).is_err());
                    } else {
                        assert_eq!(
                            read(&mut realm, kind, &handles[0]),
                            expected[kind],
                            "kind {kind}"
                        );
                    }
                    sequences += 1;
                }
                if !retired {
                    realm.release_thrown(&handles[0]).unwrap();
                    assert!(realm.release_thrown(&handles[0]).is_err());
                }
            }
        }
    }
    assert_eq!(sequences, 160);
}

#[test]
fn seeded_formatting_a_thrown_string_pays_for_its_bytes() {
    let mut fuel = Vec::new();
    for units in [8., 64. * 1024.] {
        let mut realm = module(SOURCE, Mode::Module, Limits::default()).unwrap();
        let grown = realm.start_call(
            "grow",
            &[Value::Number(units)],
            &[Shape::Number],
            &Shape::Number,
            &mut LocalHost,
        );
        assert_eq!(grown, CallOutcome::Settled(Ok(Value::Number(units))));
        let before = realm.fuel_spent();
        match realm.start_call("throwLong", &[], &[], &Shape::Unit, &mut LocalHost) {
            CallOutcome::Settled(Err(Failure::Thrown(thrown))) => {
                assert_eq!(thrown.text.len(), units as usize)
            }
            other => panic!("{other:?}"),
        }
        fuel.push(realm.fuel_spent() - before);
    }
    println!("formatting 8 and 65,536 bytes: {fuel:?} fuel");
    assert!(fuel[1] - fuel[0] >= (64 * 1024 - 8) / 4, "{fuel:?}");
}
