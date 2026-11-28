//! A match over a long shared ASCII string reads its bytes directly. The law
//! counts the realm's string-table probes during `exec` called from script;
//! the seed sends the production site (`with_regexp_ascii`) down the indexed
//! reader, and both paths must give the same answers and spend the same fuel.
#![cfg(debug_assertions)]
use exact_js_compile::compile_and_verify;
use exact_js_regexp::RegExp;
use exact_js_syntax::Mode;
use exact_js_vm::Realm;
use exact_js_vm_api::*;

struct Local;
impl Host for Local {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        panic!("unexpected host request");
    }
    fn call_sync(&mut self, op: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        panic!("unexpected synchronous host operation {op}")
    }
}

const SOURCE: &str = "
let text;
export function prepare(n) { text = 'x'.repeat(n - 3) + 'aBc'; return text.length; }
export function plain() { return /x+aBc$/.exec(text)[0].length; }
export function sticky() { const r = /x+/y; r.lastIndex = 5; return r.exec(text)[0].length; }
export function folded() { return /X+ABC$/i.exec(text)[0].length; }
export function behind() { return /(?<=x)aBc/.exec(text).index; }
export function replaced() { return text.replace(/x{64}/g, m => '.').length; }
";

/// String-table probes, fuel and answer of one call of `name` over `size` units.
fn measure(name: &str, size: usize, slow: bool) -> (u64, u64, Value) {
    let (_, code) = compile_and_verify::<Realm>(SOURCE, Mode::Module, &Default::default()).unwrap();
    let mut realm = Realm::new(Default::default(), Default::default()).with_regexp(&RegExp);
    realm.load(code).unwrap();
    if slow {
        realm.seed_slow_paths();
    }
    let n = Value::Number(size as f64);
    let call = |realm: &mut Realm, name: &str, args: &[Value], shapes: &[Shape]| match realm
        .start_call(name, args, shapes, &Shape::Number, &mut Local)
    {
        CallOutcome::Settled(Ok(v)) => v,
        other => panic!("{name}: {other:?}"),
    };
    assert_eq!(
        call(&mut realm, "prepare", &[n], &[Shape::Number]),
        Value::Number(size as f64)
    );
    realm.reset_counts();
    let fuel = realm.fuel_spent();
    let answer = call(&mut realm, name, &[], &[]);
    (
        realm.counts().string_probes.get(),
        realm.fuel_spent() - fuel,
        answer,
    )
}

#[test]
fn seeded_ascii_match_avoids_per_unit_string_index_searches() {
    for name in ["plain", "sticky", "folded", "behind", "replaced"] {
        for size in [8192, 65_536] {
            let direct = measure(name, size, false);
            let seeded = measure(name, size, true);
            eprintln!("{name} {size} units: direct {direct:?}, indexed {seeded:?}");
            // A match probes the table a bounded number of times, never per unit.
            let matches = if name == "replaced" {
                size as u64 / 64
            } else {
                1
            };
            let bound = |probes: u64| probes <= 8 * matches + 8;
            assert!(bound(direct.0), "{name} {size}: {} string probes", direct.0);
            assert!(
                !bound(seeded.0) && seeded.0 >= size as u64,
                "{name} {size}: seed"
            );
            assert_eq!(
                (direct.1, &direct.2),
                (seeded.1, &seeded.2),
                "{name} {size}"
            );
        }
    }
}
