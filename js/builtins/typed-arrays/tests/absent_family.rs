//! Everything that can make an absent property present. A generated family
//! puts every kind of object that can sit on a prototype chain under an
//! ordinary object, reads a missing property twice at one site, makes it
//! present on each link in turn (or swaps a link's prototype, or makes the
//! link non-extensible first), and reads it again at the same site. Each read
//! is checked against a computed-key read, which no site remembers, and, in a
//! development build, against a realm seeded to walk every time: live, after
//! a collection and after an image round trip. Every build also reads in a
//! realm restored from an image of fuel schedule 6, whose program holds only
//! the forms a compiler of that schedule emitted.
use exact_js_compile::compile_and_verify;
use exact_js_syntax::Mode;
use exact_js_vm::Realm;
#[cfg(debug_assertions)]
use exact_js_vm::Seed;
use exact_js_vm_api::*;
use sha2::{Digest, Sha256};

struct Local;
impl Host for Local {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        panic!("unexpected effect")
    }
    fn call_sync(&mut self, op: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        panic!("unexpected synchronous host operation {op}")
    }
}

/// Each kind of object that can be a prototype, as an expression.
const KINDS: &[(&str, &str)] = &[
    ("object", "{}"),
    ("array", "[]"),
    ("function", "(function () {})"),
    ("bound", "(function () {}).bind(null)"),
    ("typed", "new Uint8Array(2)"),
    ("arguments", "(function () { return arguments; })(1)"),
    ("number", "Object(1)"),
    ("string", "Object('s')"),
    ("boolean", "Object(true)"),
    ("error", "new Error('e')"),
    ("class", "(class A {})"),
    ("class-prototype", "(class B { m() {} }).prototype"),
    ("proxy", "new Proxy({}, {})"),
    ("global", "globalThis"),
];

/// Each way a link can make the property present, or change what the walk
/// reaches.
const CHANGES: &[(&str, &str)] = &[
    ("assign", "at.late = 7;"),
    (
        "accessor",
        "Object.defineProperty(at, 'late', {get() { return 8; }, configurable: true});",
    ),
    (
        "define",
        "Object.defineProperty(at, 'late', {value: 9, writable: true, configurable: true});",
    ),
    ("computed", "at['la' + 'te'] = 13;"),
    ("assign-from", "Object.assign(at, {late: 14});"),
    ("reflect-set", "Reflect.set(at, 'late', 15);"),
    ("set-prototype", "Object.setPrototypeOf(at, {late: 10});"),
    ("proto-setter", "at.__proto__ = {late: 11};"),
    (
        "non-extensible",
        "Object.preventExtensions(at); at.late = 12;",
    ),
];

/// The deepest chain: an object, a typed array and its two prototypes, and
/// `Object.prototype`.
const LINKS: usize = 5;

fn source(kind: &str, link: usize, change: &str) -> String {
    format!(
        "const o = Object.create({kind});
function read() {{ return o.late; }}
const links = [];
for (let x = o; x !== null; x = Object.getPrototypeOf(x)) links.push(x);
const show = v => typeof v === 'function' ? 'function' : String(v);
let junk = null;
export function setup() {{ return show(read()) + ',' + show(read()) + ':' + links.length; }}
export function churn() {{
    for (let i = 0; i < 4000; i++) junk = [i, i, i, i];
    return 'churned';
}}
export function check() {{
    const before = show(read()) + ',' + show(read());
    let note = 'ok';
    if ({link} < links.length) {{
        const at = links[{link}];
        try {{ {change} }} catch (e) {{ note = e.name; }}
    }} else {{
        note = 'none';
    }}
    return before + ' ' + note + ' ' + show(read()) + ' ' + show(o['la' + 'te']);
}}"
    )
}

fn limits() -> Limits {
    Limits {
        call_fuel: 1 << 32,
        ..Default::default()
    }
}

fn call(realm: &mut Realm, name: &str) -> String {
    match realm.start_call(name, &[], &[], &Shape::String, &mut Local) {
        CallOutcome::Settled(Ok(v)) => v.text().to_owned(),
        other => panic!("{name}: {other:?}"),
    }
}

/// An image whose embedded program names fuel schedule 6, as one written
/// before schedule 7 would.
fn as_schedule_6(image: &EncodedSnapshot) -> EncodedSnapshot {
    let mut bytes = image.bytes.clone();
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let start = if version == 21 { 20 } else { 12 };
    let len = u32::from_le_bytes(bytes[start + 32..start + 36].try_into().unwrap()) as usize;
    let code = start + 36;
    bytes[code + 8..code + 12].copy_from_slice(&6u32.to_le_bytes());
    let digest = Sha256::digest(&bytes[code..code + len]);
    bytes[start..start + 32].copy_from_slice(&digest);
    EncodedSnapshot {
        digest: Sha256::digest(&bytes).into(),
        bytes,
    }
}

/// The program in the forms a compiler of schedule 6 emitted: an image of
/// that schedule holds no instruction a later schedule introduced, and the
/// verifier refuses one that does.
fn earlier_forms(src: &str) -> <Realm as JsRealm>::VerifiedBytecode {
    let module = exact_js_syntax::parse(src, Mode::Module, &Default::default()).unwrap();
    let artifact = exact_js_compile::compile_artifact_with_helpers(&module).unwrap();
    Realm::verify_bytecode(&artifact.encode()).unwrap()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leg {
    Live,
    Collected,
    Image,
    Schedule6,
}

/// What `check` answers in one leg, with the fuel and charge of the realm
/// that answered it.
fn leg(code: &<Realm as JsRealm>::VerifiedBytecode, leg: Leg, walk: bool) -> (String, u64, usize) {
    let mut realm = Realm::with_builtins(
        limits(),
        SessionInputs::default(),
        &exact_js_typed_arrays::TypedArrays,
    );
    realm.load(code.clone()).unwrap();
    let seed = |_realm: &mut Realm| {
        #[cfg(debug_assertions)]
        if walk {
            _realm.seed(Seed::AbsentWalk);
        }
    };
    // A schedule-6 image holds no symbol transition, so it is taken before
    // the module first runs and the module runs under schedule 6 from there.
    if leg == Leg::Schedule6 {
        let image = as_schedule_6(&Realm::encode_snapshot(&realm.snapshot().unwrap()));
        realm = realm.restore_in_session(&image, limits(), None).unwrap();
    }
    seed(&mut realm);
    let setup = call(&mut realm, "setup");
    let mut realm = match leg {
        Leg::Live | Leg::Schedule6 => realm,
        Leg::Collected => {
            #[cfg(debug_assertions)]
            realm.reset_counts();
            call(&mut realm, "churn");
            #[cfg(debug_assertions)]
            assert!(realm.counts().collections.get() > 0, "the churn collected");
            realm
        }
        Leg::Image => {
            let image = Realm::encode_snapshot(&realm.snapshot().unwrap());
            let mut restored = realm.restore_in_session(&image, limits(), None).unwrap();
            seed(&mut restored);
            restored
        }
    };
    let check = call(&mut realm, "check");
    (
        format!("{setup} {check}"),
        realm.fuel_spent(),
        realm.charged_bytes(),
    )
}

/// The read after the change answers what the computed-key read answers.
fn consistent(answer: &str) -> bool {
    let words: Vec<_> = answer.split(' ').collect();
    words.len() == 5 && words[3] == words[4]
}

#[test]
fn every_change_that_can_make_an_absent_property_present_is_seen() {
    let mut failures = vec![];
    let mut cases = 0;
    let mut changed = 0;
    for &(name, kind) in KINDS {
        for link in 0..LINKS {
            for &(label, change) in CHANGES {
                let src = source(kind, link, change);
                let (_, code) =
                    compile_and_verify::<Realm>(&src, Mode::Module, &Default::default())
                        .unwrap_or_else(|e| panic!("{name} {link} {label}: {e:?}"));
                let earlier = earlier_forms(&src);
                for which in [Leg::Live, Leg::Collected, Leg::Image, Leg::Schedule6] {
                    let code = if which == Leg::Schedule6 {
                        &earlier
                    } else {
                        &code
                    };
                    let direct = leg(code, which, false);
                    if direct.0.contains(" none ") {
                        continue;
                    }
                    cases += 1;
                    let case = format!("{name} link {link} {label} {which:?}");
                    if !consistent(&direct.0) {
                        failures.push(format!("{case}: {}", direct.0));
                    }
                    if !direct.0.ends_with(" undefined undefined") {
                        changed += 1;
                    }
                    #[cfg(debug_assertions)]
                    {
                        let walked = leg(code, which, true);
                        if walked != direct {
                            failures.push(format!("{case}: {direct:?} walking {walked:?}"));
                        }
                    }
                }
            }
        }
    }
    eprintln!("{cases} cases, {changed} made the property present");
    // Every kind reaches `Object.prototype` within five links; a floor for
    // each leg on the cases and on those that make the property present
    // keeps the family from passing by refusing what it generates.
    assert!(cases >= 450 * 4, "{cases} cases");
    assert!(changed >= 375 * 4, "{changed} made the property present");
    assert!(
        failures.is_empty(),
        "{} of {cases}:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// The two chains the reviews broke, as written.
#[test]
fn an_absence_behind_an_array_or_a_function_is_forgotten_when_it_appears() {
    for (setup, expected) in [
        (
            "const p = Array.prototype, o = Object.create([]);
             function read() { return o.late; }
             export function main() { read(); p.late = 7; return String(read()); }",
            "7",
        ),
        (
            "function f() {}
             const o = Object.create(f);
             function read() { return o.noSuch; }
             export function main() { read(); Function.prototype.noSuch = 1; return String(read()); }",
            "1",
        ),
    ] {
        let (_, code) = compile_and_verify::<Realm>(setup, Mode::Module, &Default::default()).unwrap();
        let mut realm = Realm::new(limits(), Default::default());
        realm.load(code.clone()).unwrap();
        assert_eq!(call(&mut realm, "main"), expected, "{setup}");
        // Admitting the absence by the edges a second walk follows remembers
        // it past a link no epoch guards.
        #[cfg(debug_assertions)]
        {
            let mut seeded = Realm::new(limits(), Default::default());
            seeded.load(code).unwrap();
            seeded.seed(Seed::AdmissionWalk);
            assert_eq!(call(&mut seeded, "main"), "undefined", "{setup}");
        }
    }
}
