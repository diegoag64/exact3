//! Compare simultaneous live allocation and charge at the boundaries in
//! LLP 1189 §5.4. Each scenario has its own process and allocator baseline.
#![cfg(all(target_os = "linux", target_env = "gnu"))]
use exact_js_compile::compile_and_verify;
use exact_js_syntax::Mode;
use exact_js_vm::Realm;
use exact_js_vm_api::*;
#[path = "support/allocation_counter.rs"]
mod counter;
use counter::{LIVE, PEAK};
use std::sync::atomic::Ordering::Relaxed;

struct Local;
impl Host for Local {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        panic!("unexpected effect")
    }
    fn call_sync(&mut self, op: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        panic!("unexpected synchronous host operation {op}")
    }
}

/// Resident memory of this process, from the kernel.
fn resident() -> usize {
    let status = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap();
    let line = status
        .lines()
        .find(|line| line.starts_with("Rss:"))
        .unwrap();
    line.split_whitespace()
        .nth(1)
        .unwrap()
        .parse::<usize>()
        .unwrap()
        * 1024
}

const MIB: usize = 1 << 20;

fn limits() -> Limits {
    Limits {
        heap_bytes: 64 * MIB,
        call_fuel: 1 << 36,
        task_fuel: 1 << 36,
        snapshot_holder_bytes: 64 * MIB,
    }
}

fn call(realm: &mut Realm, name: &str, n: f64) -> Result<Value, Failure> {
    match realm.start_call(
        name,
        &[Value::Number(n)],
        &[Shape::Number],
        &Shape::Number,
        &mut Local,
    ) {
        CallOutcome::Settled(answer) => answer,
        other => panic!("{name}: {other:?}"),
    }
}

/// The bound LLP 1189 §5.4 states for live backing memory.
fn bound(charged: usize) -> usize {
    charged + charged * 15 / 100 + 256 * 1024
}

// The Linux system allocator exposes free arena space separately from live
// allocations. Those pages may remain resident until the arena releases them.
#[repr(C)]
struct MallInfo {
    arena: usize,
    ordblks: usize,
    smblks: usize,
    hblks: usize,
    hblkhd: usize,
    usmblks: usize,
    fsmblks: usize,
    uordblks: usize,
    fordblks: usize,
    keepcost: usize,
}
unsafe extern "C" {
    fn mallinfo2() -> MallInfo;
    fn malloc_trim(pad: usize) -> i32;
}

fn free_arena() -> usize {
    // SAFETY: mallinfo2 takes no arguments and returns the ten size_t fields by value.
    unsafe { mallinfo2().fordblks }
}

struct Baseline {
    live: usize,
    rss: usize,
    free_arena: usize,
}

impl Baseline {
    fn read() -> Self {
        Self {
            live: LIVE.load(Relaxed),
            rss: resident(),
            free_arena: free_arena(),
        }
    }
}

struct Reading {
    failures: Vec<String>,
}
impl Reading {
    fn judge(&mut self, scenario: &str, baseline: &Baseline, charged: usize, cap: usize) {
        let live = LIVE.load(Relaxed).saturating_sub(baseline.live);
        let rss = resident().saturating_sub(baseline.rss);
        let free = free_arena().saturating_sub(baseline.free_arena);
        let live_bound = bound(charged);
        // One fixed overhead allowance for VM backing and one for resident
        // allocator pages. Free arena growth must explain the excess over
        // the live bound, and the host must actually be able to reclaim it.
        let allowance = bound(cap) - cap;
        let rss_bound = live_bound.saturating_add(free).min(cap + 2 * allowance);
        eprintln!("{scenario}: allocator {live}, charge {charged}, live bound {live_bound}, resident above baseline {rss}, extra free arena {free}, resident bound {rss_bound}");
        let reclaimed_rss = if rss > live_bound {
            // SAFETY: this child owns the reading. glibc returns idle pages;
            // the realm and every live heap allocation remain in place.
            unsafe { malloc_trim(0) };
            let after = resident().saturating_sub(baseline.rss);
            eprintln!("{scenario}: resident after returning free arena pages {after}");
            after
        } else {
            rss
        };
        if live > live_bound || rss > rss_bound || reclaimed_rss > live_bound {
            self.failures.push(format!(
                "{scenario}: allocator {live} and reclaimed resident {reclaimed_rss} (bound {live_bound}), untreated resident {rss} (bound {rss_bound})"
            ));
        }
    }
}

fn with_buffers() -> Realm {
    Realm::with_builtins(
        limits(),
        Default::default(),
        &exact_js_typed_arrays::TypedArrays,
    )
}

const POPULATION: &str = "let kept = null;
export function fill(n) {
    kept = [];
    for (let i = 0; i < n; i++) kept.push(KIND);
    return kept.length;
}
export function keepLast(n) {
    kept = [kept[kept.length - 1]];
    return 1;
}
export function drop(n) {
    kept = null;
    return 0;
}
export function big(mib) {
    const b = new Uint8Array(mib * 1048576);
    b.fill(1);
    kept = [kept, b];
    return b.length;
}";

/// Fills the heap with `n` small records of one kind, drops them (or all
/// but the last made), then allocates and touches one large buffer.
fn population(reading: &mut Reading, kind: &str, record: &str, keep_last: bool) {
    let source = POPULATION.replace("KIND", record);
    let (_, code) =
        compile_and_verify::<Realm>(&source, Mode::Module, &Default::default()).unwrap();
    let baseline = Baseline::read();
    let mut realm = with_buffers();
    realm.load(code).unwrap();
    let count = if kind == "objects" {
        620_000.0
    } else {
        310_000.0
    };
    assert_eq!(
        call(&mut realm, "fill", count).unwrap(),
        Value::Number(count)
    );
    let full = realm.charged_bytes();
    assert!(
        full >= limits().heap_bytes * 4 / 5,
        "fill stopped at {full} bytes"
    );
    reading.judge(
        &format!("{kind} at fill"),
        &baseline,
        full,
        limits().heap_bytes,
    );
    call(&mut realm, if keep_last { "keepLast" } else { "drop" }, 0.0).unwrap();
    assert_eq!(
        call(&mut realm, "big", 32.0).unwrap(),
        Value::Number((32 * MIB) as f64)
    );
    let scenario = format!("{kind}, keep last {keep_last}, then a 32 MiB buffer");
    reading.judge(
        &scenario,
        &baseline,
        realm.charged_bytes(),
        limits().heap_bytes,
    );
    drop(realm);
}

/// Repeated snapshots and forks of a realm whose handle table is mostly
/// vacant: what every holder clones is judged against the realm's charge
/// and the holder budget each holder reserved from.
fn snapshots(reading: &mut Reading) {
    let source = POPULATION.replace("KIND", "{i}");
    let (_, code) =
        compile_and_verify::<Realm>(&source, Mode::Module, &Default::default()).unwrap();
    let baseline = Baseline::read();
    let mut realm = with_buffers();
    realm.load(code).unwrap();
    call(&mut realm, "fill", 100_000.0).unwrap();
    call(&mut realm, "keepLast", 0.0).unwrap();
    // A collection empties the population's pages.
    call(&mut realm, "big", 8.0).unwrap();
    call(&mut realm, "keepLast", 0.0).unwrap();
    call(&mut realm, "big", 1.0).unwrap();
    let mut held = vec![];
    let mut forks = vec![];
    let mut refused = 0;
    for i in 0..24 {
        match realm.snapshot() {
            Ok(s) => {
                if i % 2 == 0 {
                    match Realm::fork(&s) {
                        Ok(f) => forks.push(f),
                        Err(_) => refused += 1,
                    }
                }
                held.push(s)
            }
            Err(_) => refused += 1,
        }
    }
    let scenario = format!(
        "{} snapshots and {} forks of a mostly vacant table ({refused} refused)",
        held.len(),
        forks.len()
    );
    // Every holder reserves from the one holder budget, so the realm and
    // its holders together are charged at most the heap and holder limits.
    let bytes = realm.charged_bytes();
    let reserved = bytes * (held.len() + forks.len());
    assert!(reserved <= limits().snapshot_holder_bytes);
    assert!(!held.is_empty() && !forks.is_empty() && refused > 0);
    reading.judge(
        &scenario,
        &baseline,
        bytes + reserved,
        limits().heap_bytes + limits().snapshot_holder_bytes,
    );
    drop((held, forks, realm));
}

/// Enumerates an object whose one key is very long, repeatedly in a turn.
fn long_name(reading: &mut Reading) {
    let source = "export function main(mib) {
        const o = {};
        o['k'.repeat(mib * 1048576)] = 1;
        let n = 0;
        for (let i = 0; i < 4; i++) n += Object.keys(o)[0].length;
        return n;
    }";
    let (_, code) = compile_and_verify::<Realm>(source, Mode::Module, &Default::default()).unwrap();
    let baseline = Baseline::read();
    let mut realm = with_buffers();
    realm.load(code).unwrap();
    let answer = call(&mut realm, "main", 12.0);
    assert_eq!(answer, Ok(Value::Number((48 * MIB) as f64)));
    let scenario = format!(
        "a 12 MiB property name listed four times in a turn ({})",
        if answer.is_ok() {
            "answered"
        } else {
            "refused"
        }
    );
    reading.judge(
        &scenario,
        &baseline,
        realm.charged_bytes(),
        limits().heap_bytes,
    );
}

/// A module of many functions, only the last of which reads a name.
fn many_functions(reading: &mut Reading) {
    let mut source = String::new();
    // Wrappers of 1,000 each keep every function's registers in bounds.
    for i in 0..20_000 {
        if i % 1000 == 0 {
            source.push_str(&format!("function wrapper{i}() {{\n"));
        }
        source.push_str(&format!("function f{i}() {{ return {i}; }}\n"));
        if i % 1000 == 999 {
            source.push_str("return 0;\n}\n");
        }
    }
    source.push_str("export function main(n) { const o = {a: n}; return o.a; }\n");
    let (_, code) =
        compile_and_verify::<Realm>(&source, Mode::Module, &Default::default()).unwrap();
    let baseline = Baseline::read();
    let mut realm = with_buffers();
    realm.load(code).unwrap();
    call(&mut realm, "main", 1.0).unwrap();
    reading.judge(
        "the first named read in the last of 20,000 functions",
        &baseline,
        realm.charged_bytes(),
        limits().heap_bytes,
    );
}

#[test]
fn real_memory_stays_within_the_charge() {
    let mut reading = Reading { failures: vec![] };
    // Give each scenario its own resident baseline and allocator arenas.
    let cases = [
        "objects-dropped",
        "objects-kept",
        "strings-dropped",
        "strings-kept",
        "holders",
        "name",
        "functions",
    ];
    if let Ok(case) = std::env::var("EXACT_JS_MEMORY_CASE") {
        match case.as_str() {
            "objects-dropped" => population(&mut reading, "objects", "{i}", false),
            "objects-kept" => population(&mut reading, "objects", "{i}", true),
            "strings-dropped" => population(&mut reading, "strings", "'s' + i", false),
            "strings-kept" => population(&mut reading, "strings", "'s' + i", true),
            "holders" => snapshots(&mut reading),
            "name" => long_name(&mut reading),
            "functions" => many_functions(&mut reading),
            _ => panic!("unknown memory case {case}"),
        }
    } else {
        for case in cases {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "real_memory_stays_within_the_charge",
                    "--nocapture",
                ])
                .env("EXACT_JS_MEMORY_CASE", case)
                .status()
                .unwrap();
            if !status.success() {
                reading.failures.push(format!("{case}: {status}"));
            }
        }
    }
    let peak = PEAK.load(Relaxed);
    eprintln!(
        "allocator peak {} KiB (diagnostic only, no peak bound)",
        peak / 1024
    );
    assert!(
        reading.failures.is_empty(),
        "{}",
        reading.failures.join("\n")
    );
}
