//! Every image a host can take restores. Each stateful built-in is driven
//! over inputs whose element kinds change mid-stream; at every suspension
//! between pulls the realm is encoded, restored and encoded again, the two
//! images agree, and the restored realm continues with the live realm's
//! answers and fuel.
use exact_js_conformance::{module, LocalHost};
use exact_js_syntax::Mode;
use exact_js_vm::Realm;
use exact_js_vm_api::{CallOutcome, JsRealm, Limits, Shape, Value};

const PRELUDE: &str = r#"
    const kinds = () => [1, 2, 2.5, {a: 1}, 's', -0, null, [3], 7];
    const source = () => {
        const seq = kinds();
        let i = 0;
        return {
            next() { return i < seq.length ? {value: seq[i++], done: false} : {value: undefined, done: true}; },
            return() { return {done: true}; },
            [Symbol.iterator]() { return this; },
        };
    };
    const show = (v) => v === undefined ? 'u' : typeof v === 'function' ? 'f' : JSON.stringify(v);
    let it, settled = [], resolvers = [];
    export function pull() {
        if (resolvers.length > 0) {
            const k = kinds();
            const r = resolvers.shift();
            r(k[resolvers.length % k.length]);
            return settled.join('|');
        }
        if (it === undefined) return settled.join('|');
        const r = it.next();
        return (r.done ? 'done:' : 'value:') + show(r.value);
    }
"#;

/// One stateful built-in each, with the number of pulls that drive it.
const CASES: &[(&str, &str, usize)] = &[
    ("map", "it = Iterator.from(source()).map((v, i) => i % 2 ? v : [v]);", 10),
    ("filter", "it = Iterator.from(source()).filter((v, i) => i !== 1);", 10),
    ("take", "it = Iterator.from(source()).take(6);", 8),
    ("drop", "it = Iterator.from(source()).drop(2);", 9),
    ("flatMap", "it = Iterator.from(source()).flatMap(v => [v, 1.5, 'x']);", 30),
    ("chunks", "it = Iterator.from(source()).chunks(2);", 7),
    ("windows", "it = Iterator.from(source()).windows(2);", 10),
    ("windows-partial", "it = Iterator.from([1, {}]).windows(3, 'allow-partial');", 3),
    ("zip-one", "it = Iterator.zip([source()]);", 11),
    ("zip-two", "it = Iterator.zip([source(), kinds().reverse()]);", 11),
    ("zip-longest", "it = Iterator.zip([source(), [1]], {mode: 'longest', padding: [0.5, {}]});", 11),
    ("zipKeyed", "it = Iterator.zipKeyed({a: source(), b: kinds()}, {mode: 'strict'});", 11),
    ("concat", "it = Iterator.concat(kinds(), source());", 20),
    ("generator", "it = (function* () { const acc = []; for (const v of source()) { acc.push(v); yield acc.length; } yield acc; })();", 12),
    (
        "allKeyed",
        "const ps = {}; for (const key of ['a', 'b', 'c']) ps[key] = new Promise(r => resolvers.push(r)); \
         Promise.allKeyed(ps).then(v => settled.push(show(v)));",
        4,
    ),
    (
        "allSettledKeyed",
        "const ps = {}; for (const key of ['a', 'b']) ps[key] = new Promise(r => resolvers.push(r)); \
         ps.c = Promise.reject({e: 1.5}); Promise.allSettledKeyed(ps).then(v => settled.push(show(v)));",
        3,
    ),
    (
        "groupBy",
        "const g = Object.groupBy(kinds(), v => typeof v); const m = Map.groupBy(kinds(), v => v === null); \
         it = Iterator.from([g.number, g.object, m.get(true), m.get(false)]);",
        5,
    ),
];

fn realm(case: &str) -> Realm {
    let source = format!("{PRELUDE}\nexport function start() {{ {case} return true; }}");
    let mut r = module(&source, Mode::Module, Limits::default()).unwrap();
    let started = r.start_call("start", &[], &[], &Shape::Bool, &mut LocalHost);
    assert_eq!(
        started,
        CallOutcome::Settled(Ok(Value::Bool(true))),
        "{case}"
    );
    r
}

fn pull(r: &mut Realm) -> (CallOutcome, u64) {
    let before = r.fuel_spent();
    let outcome = r.start_call("pull", &[], &[], &Shape::String, &mut LocalHost);
    (outcome, r.fuel_spent() - before)
}

/// Encodes, restores and encodes again; the restored realm on success.
fn round_trip(r: &mut Realm) -> Result<Realm, String> {
    let image = Realm::encode_snapshot(&r.snapshot().map_err(|e| format!("snapshot: {e:?}"))?);
    let restored =
        Realm::from_checkpoint(&image, Limits::default()).map_err(|e| format!("restore: {e:?}"))?;
    let again = Realm::encode_snapshot(&restored.snapshot().unwrap());
    if again.bytes != image.bytes {
        return Err("the restored image encodes differently".into());
    }
    Ok(restored)
}

#[test]
fn seeded_every_suspension_of_a_stateful_built_in_restores() {
    let mut failures = Vec::new();
    let mut images = 0;
    for &(name, case, pulls) in CASES {
        let mut live = realm(case);
        let answers: Vec<_> = (0..pulls).map(|_| pull(&mut live)).collect();
        assert!(
            answers
                .iter()
                .all(|(a, _)| matches!(a, CallOutcome::Settled(Ok(_)))),
            "{name}: {answers:?}"
        );
        for k in 0..=pulls {
            let mut current = realm(case);
            for _ in 0..k {
                pull(&mut current);
            }
            images += 1;
            match round_trip(&mut current) {
                Ok(mut restored) => {
                    let resumed: Vec<_> = (k..pulls).map(|_| pull(&mut restored)).collect();
                    if resumed != answers[k..] {
                        failures.push(format!(
                            "{name} after {k}: {resumed:?} != {:?}",
                            &answers[k..]
                        ));
                    }
                }
                Err(e) => failures.push(format!("{name} after {k}: {e}")),
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {images} images: {failures:#?}",
        failures.len()
    );
    println!("{images} images restored");
}
