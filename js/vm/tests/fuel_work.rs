//! Work a turn does that fuel does not obviously pay for, counted where it
//! happens, beside the fuel the turn is debited: handle slots the
//! collector's mark reset and sweep visit, entries of the per-turn caches
//! made invalid, and entries the feedback table allocates. The laws, at two
//! sizes eightfold apart: the collector visits at most 64 slots for each
//! unit of fuel it debits, plus 64 a collection, as it marks 64 records a
//! unit (LLP 1189 §5.5); a cache entry made invalid or a feedback entry
//! allocated is at most 64 for each unit of fuel the turn spends, plus 1,024
//! a turn.
#![cfg(debug_assertions)]
use exact_js_compile::compile_and_verify;
use exact_js_syntax::Mode;
use exact_js_vm::{Counts, Realm, Seed};
use exact_js_vm_api::*;

struct Local;
impl Host for Local {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        panic!("unexpected effect")
    }
    fn call_sync(&mut self, op: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        panic!("unexpected synchronous host operation {op}")
    }
}

fn limits() -> Limits {
    Limits {
        heap_bytes: 64 << 20,
        call_fuel: 1 << 36,
        task_fuel: 1 << 36,
        ..Default::default()
    }
}

fn realm(source: &str, seed: Option<Seed>) -> Realm {
    let (_, code) = compile_and_verify::<Realm>(source, Mode::Module, &Default::default()).unwrap();
    let mut realm = Realm::new(limits(), Default::default());
    realm.load(code).unwrap();
    if let Some(seed) = seed {
        realm.seed(seed);
    }
    realm
}

fn call(realm: &mut Realm, name: &str, n: f64) {
    match realm.start_call(
        name,
        &[Value::Number(n)],
        &[Shape::Number],
        &Shape::Number,
        &mut Local,
    ) {
        CallOutcome::Settled(Ok(Value::Number(_))) => {}
        other => panic!("{name}: {other:?}"),
    }
}

/// The counts and fuel of `turns` calls of `name`.
fn measured(realm: &mut Realm, name: &str, n: f64, turns: usize) -> (Counts, u64) {
    realm.reset_counts();
    let before = realm.fuel_spent();
    for _ in 0..turns {
        call(realm, name, n);
    }
    (realm.counts(), realm.fuel_spent() - before)
}

fn within(work: u64, fuel: u64, turns: usize) -> bool {
    work <= 64 * fuel + 1024 * turns as u64
}

const SPARSE: &str = "let kept = null;
export function fill(n) {
    kept = [];
    for (let i = 0; i < n; i++) kept.push({i});
    return kept.length;
}
export function keepLast(n) {
    kept = [kept[kept.length - 1]];
    return 1;
}
export function churn(n) {
    let k = 0;
    for (let i = 0; i < n; i++) k += [i].length;
    return k;
}";

/// After a large population dies, short-lived garbage collects against a
/// handle table whose live records are few. The seed scans without paying.
#[test]
fn seeded_collection_visits_are_paid_for_on_a_sparse_heap() {
    let mut failures = vec![];
    for seed in [None, Some(Seed::CollectorRange)] {
        for population in [25_000, 200_000] {
            let mut realm = realm(SPARSE, seed);
            call(&mut realm, "fill", population as f64);
            call(&mut realm, "keepLast", 0.0);
            let (counts, fuel) = measured(&mut realm, "churn", 400_000.0, 1);
            let slots = counts.collector_slots.get();
            let paid = counts.collector_fuel.get();
            let collections = counts.collections.get();
            eprintln!(
                "{seed:?} {population} died: {slots} collector slots in {collections} \
                 collections, {paid} of the turn's {fuel} fuel debited by the collector"
            );
            let holds = collections > 0 && slots <= 64 * paid + 64 * collections;
            if holds != seed.is_none() {
                failures.push(format!(
                    "{seed:?} {population}: {slots} slots in {collections} collections for {paid} fuel"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A module with a large constant pool whose turns each use one string.
/// The seed empties every constant's entry at each turn.
#[test]
fn seeded_cache_invalidation_follows_use() {
    let mut failures = vec![];
    for seed in [None, Some(Seed::ConstantSweep)] {
        for constants in [2_500, 20_000] {
            let mut source = String::from("function unused() { return [");
            for i in 0..constants {
                source.push_str(&format!("'c{i}',"));
            }
            source.push_str("]; }\nexport function main(n) { return 'one'.length + n; }\n");
            let mut realm = realm(&source, seed);
            call(&mut realm, "main", 0.0);
            let turns = 16;
            let (counts, fuel) = measured(&mut realm, "main", 1.0, turns);
            let cleared = counts.cache_entries_cleared.get();
            eprintln!(
                "{seed:?} {constants} constants: {cleared} cache entries cleared in {turns} turns for {fuel} fuel"
            );
            // The seed's excess must show at the larger size.
            if within(cleared, fuel, turns) != (seed.is_none() || constants < 20_000) {
                failures.push(format!(
                    "{seed:?} {constants}: {cleared} cleared for {fuel} fuel"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A module of many functions without sites before one with a site. The
/// seed gives the feedback table a row for every function before it.
#[test]
fn seeded_feedback_entries_are_paid_for() {
    let mut failures = vec![];
    for seed in [None, Some(Seed::FeedbackRows)] {
        for functions in [1_000, 8_000] {
            let mut source = String::new();
            // Wrappers of 1,000 each keep every function's registers in bounds.
            for i in 0..functions {
                if i % 1000 == 0 {
                    source.push_str(&format!("function wrapper{i}() {{\n"));
                }
                source.push_str(&format!("function f{i}() {{ return {i}; }}\n"));
                if i % 1000 == 999 {
                    source.push_str("return 0;\n}\n");
                }
            }
            source.push_str("export function warm(n) { return n; }\n");
            source.push_str("export function main(n) { const o = {a: n}; return o.a; }\n");
            let mut realm = realm(&source, seed);
            call(&mut realm, "warm", 0.0);
            let (counts, fuel) = measured(&mut realm, "main", 1.0, 1);
            let entries = counts.feedback_entries.get();
            eprintln!("{seed:?} {functions} functions: {entries} feedback entries for {fuel} fuel");
            if within(entries, fuel, 1) != (seed.is_none() || functions < 8_000) {
                failures.push(format!(
                    "{seed:?} {functions}: {entries} entries for {fuel} fuel"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
