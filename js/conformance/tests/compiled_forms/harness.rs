//! Runs a generated case in two forms and reads what each gives.
use exact_js_compile::{compile_artifact_seeded, Seeds};
use exact_js_conformance::LocalHost;
use exact_js_syntax::Mode;
use exact_js_vm::{Realm, Seed};
use exact_js_vm_api::{bytecode::Op, CallOutcome, JsRealm, Limits, Shape};

/// An answer or error, the fuel of the call and the charge at its end.
pub type Reading = (String, u64, usize);

pub fn stressed() -> bool {
    std::env::var_os("EXACT_JS_GC_STRESS").is_some()
}

/// A module whose `main` runs `body` as the function `home(p, q)` called with
/// 3 and 4, and answers what it returned or threw with what it logged.
pub fn module(prelude: &str, body: &str) -> String {
    format!(
        "let log = '';
{prelude}
function home(p, q) {{ {body} }}
export function main() {{
    log = '';
    let r;
    try {{ r = home(3, 4); }} catch (e) {{ return 'thrown ' + log + '|' + (e && e.constructor ? e.constructor.name + ':' + e.message : String(e)); }}
    return 'returned ' + log + '=' + String(r);
}}"
    )
}

pub fn realm(source: &str, seeds: Seeds, seed: Option<Seed>) -> Realm {
    let module = exact_js_syntax::parse(source, Mode::Module, &Default::default())
        .unwrap_or_else(|e| panic!("{e:?}\n{source}"));
    let artifact = compile_artifact_seeded(&module, seeds).unwrap();
    let code = Realm::verify_bytecode(&artifact.encode())
        .unwrap_or_else(|e| panic!("{}: {}\n{source}", e.code, e.message));
    let mut realm = Realm::new(limits(), Default::default());
    if let Some(seed) = seed {
        realm.seed(seed);
    }
    realm.load(code).unwrap();
    realm.reset_counts();
    realm
}

fn limits() -> Limits {
    Limits {
        call_fuel: 10_000_000,
        ..Limits::default()
    }
}

pub fn call(realm: &mut Realm) -> Reading {
    let before = realm.fuel_spent();
    let answer = match realm.start_call("main", &[], &[], &Shape::String, &mut LocalHost) {
        CallOutcome::Settled(Ok(value)) => value.text().to_owned(),
        other => format!("{other:?}"),
    };
    (answer, realm.fuel_spent() - before, realm.charged_bytes())
}

/// `main`'s reading, then its reading again in the realm restored from the
/// image taken after the first call, which the live realm's second call must
/// equal; and how often the live realm executed `op` over its calls.
pub fn readings(source: &str, seeds: Seeds, seed: Option<Seed>, op: Op) -> ([Reading; 2], u64) {
    let mut live = realm(source, seeds, seed);
    let first = call(&mut live);
    // A call the realm cannot continue from (it ran out of fuel) has no
    // image; its reading stands for both.
    let Ok(snapshot) = live.snapshot() else {
        eprintln!("no image after {}: {source}", first.0);
        return ([first.clone(), first], 0);
    };
    let image = Realm::encode_snapshot(&snapshot);
    let mut restored = Realm::from_checkpoint(&image, limits()).unwrap();
    if let Some(seed) = seed {
        restored.seed(seed);
    }
    let again = call(&mut restored);
    assert_eq!(again, call(&mut live), "restored and live differ: {source}");
    // An instruction of five operands is counted where it is executed.
    let counts = live.counts();
    let executed = counts.ops[op as usize]
        .get()
        .max(counts.general[op as usize].get());
    ([first, again], executed)
}

/// What a family gave: its cases, those that end in an error, those whose
/// two forms differ, and how often each form executed the counted opcode.
pub struct Outcome {
    pub cases: usize,
    pub errors: usize,
    pub differ: Vec<String>,
    pub executed: (u64, u64),
}

/// One form of a case: how it is compiled and how its realm is seeded.
#[derive(Clone, Copy, Default)]
pub struct Form {
    pub seeds: Seeds,
    pub seed: Option<Seed>,
}

/// Runs every case (one in ten under collection stress) in `form` and in
/// `general`. The answers must be equal, live and after an image round trip.
/// Fuel and charge differ between the forms, which is what a form is for.
pub fn compare(cases: &[String], form: Form, general: Form, op: Op) -> Outcome {
    let stride = if stressed() { 10 } else { 1 };
    let mut outcome = Outcome {
        cases: 0,
        errors: 0,
        differ: vec![],
        executed: (0, 0),
    };
    for source in cases.iter().step_by(stride) {
        let (a, executed_a) = readings(source, form.seeds, form.seed, op);
        let (b, executed_b) = readings(source, general.seeds, general.seed, op);
        outcome.cases += 1;
        outcome.errors += usize::from(!a[0].0.starts_with("returned "));
        outcome.executed.0 += executed_a;
        outcome.executed.1 += executed_b;
        if a[0].0 != b[0].0 || a[1].0 != b[1].0 {
            outcome
                .differ
                .push(format!("{a:?} against {b:?}:\n{source}"));
        }
    }
    outcome
}
