//! For R six-number rows, a cold result has 6R reads and zero writes. A round
//! trip also has 6R writes. Each uses six identifiers per runtime and zero JSI
//! property-name enumerations. The numeric reply has 5 + 55R bytes and decodes
//! with two allocations (vector and retained items) for the list and each row.
//! Settlement can read `then` once on the export result, even if it is also a
//! declared field. With diagnostics enabled development retains and scans the
//! first min(R, 32) records after conversion and visits their six keys once.
//! Development keeps at most 16 names and 1,024 warning bytes. With diagnostics
//! off the runtime captures no diagnostic intrinsic, records or keys. Argument
//! records independently capture the object prototype. Recordless signatures
//! register no schema rows.

#[path = "../../src/wire.rs"]
mod wire;

use super::{fixture, record};
use exact_hermes_sys::{
    exact_hermes_call_export, exact_hermes_create, exact_hermes_destroy, exact_hermes_eval_hbc,
    exact_hermes_test_wire, ExactBytesOut, ExactHermesRt, ExactHostCallbacks, ExactWireWork,
    EXACT_HERMES_OK,
};
use exact_js_api::CallSignature;
use exact_js_value::Shape;
use exact_plan::Value;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ffi::{c_void, CStr};
use std::ptr;
use std::time::{Duration, Instant};

struct MeasureAllocations;

thread_local! {
    static ALLOCATIONS: Cell<Option<usize>> = const { Cell::new(None) };
}

unsafe impl GlobalAlloc for MeasureAllocations {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|count| {
            if let Some(previous) = count.get() {
                count.set(Some(previous + 1));
            }
        });
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: MeasureAllocations = MeasureAllocations;

struct Runtime(*mut ExactHermesRt);

impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe { exact_hermes_destroy(self.0) };
    }
}

const FIELDS: [&str; 6] = ["a", "b", "c", "d", "e", "f"];

fn numeric_rows(rows: usize) -> Value {
    Value::list(
        (0..rows)
            .map(|row| {
                Value::record(
                    (0..FIELDS.len())
                        .map(|slot| Value::Number((row * FIELDS.len() + slot) as f64))
                        .collect(),
                )
            })
            .collect(),
    )
}

fn measure(
    rows: usize,
    round_trip: bool,
    named: bool,
    diagnostics: bool,
    seed: u8,
) -> (ExactWireWork, usize) {
    let row = record(&FIELDS.map(|name| (name, Shape::Number)));
    let list = Shape::List(Box::new(row));
    let source = if round_trip {
        "function run(rows) { return rows; }"
    } else {
        "function run(count) { return Array.from({length: count}, (_, i) => {\n\
         const n = i * 6; return { f: n+5, e: n+4, d: n+3, c: n+2, b: n+1, a: n }; }); }"
    };
    let expected = numeric_rows(rows);
    let signature = CallSignature {
        args: vec![if round_trip {
            list.clone()
        } else {
            Shape::Number
        }],
        result: Some(list),
    };
    let args = if round_trip {
        expected.clone()
    } else {
        Value::Number(rows as f64)
    };
    let signature = (!named).then_some(&signature);
    let (work, allocations, bytes, elapsed) =
        measure_call(source, signature, args, expected, diagnostics, seed);
    if !named {
        assert_eq!(bytes, 5 + 55 * rows);
    }
    eprintln!(
        "{rows} rows, round trip {round_trip}, named {named}, diagnostics {diagnostics}, seed {seed}: {} names, {} ids, {} reads, {} writes, {} schema rows, {} intrinsics, {} captured, {} scans, {} keys, {allocations} allocations, {:.3}ms",
        work.names, work.identifiers, work.reads, work.writes, work.schema_rows,
        work.intrinsics, work.diagnostic_records, work.diagnostic_scans, work.diagnostic_keys, elapsed.as_secs_f64() * 1000.0
    );
    (work, allocations)
}

unsafe extern "C" fn discard_diagnostic(
    _: *mut c_void,
    _: *const u8,
    _: usize,
    _: *const u8,
    _: usize,
) {
}

fn measure_call(
    source: &str,
    signature: Option<&CallSignature>,
    arg: Value,
    expected: Value,
    diagnostics: bool,
    seed: u8,
) -> (ExactWireWork, usize, usize, Duration) {
    let (_, module) = fixture(source);
    let shapes = signature.map_or_else(Vec::new, |sig| wire::encode_signature(sig).unwrap());
    let result = signature.and_then(|sig| sig.result.as_ref());
    let reply_tags = result
        .filter(|_| shapes.is_empty())
        .map(|shape| wire::reply_tags(shape).unwrap());
    let args = wire::encode_args(&[arg], signature.map(|sig| sig.args.as_slice())).unwrap();
    let mut work = ExactWireWork {
        seed,
        ..Default::default()
    };
    let mut error = [0; 512];
    let runtime = Runtime(unsafe {
        exact_hermes_create(
            64 * 1024 * 1024,
            true,
            false,
            ExactHostCallbacks {
                ctx: ptr::null_mut(),
                console_fn: None,
                diagnostic_fn: diagnostics.then_some(discard_diagnostic),
                random_bytes_fn: None,
                random_uuid_fn: None,
                sha_digest_fn: None,
                url_parse_fn: None,
            },
            shapes.as_ptr(),
            shapes.len(),
            error.as_mut_ptr(),
            error.len(),
        )
    });
    assert!(
        !runtime.0.is_null(),
        "{}",
        unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy()
    );
    let status = unsafe {
        exact_hermes_test_wire(runtime.0, &mut work);
        exact_hermes_eval_hbc(
            runtime.0,
            module.bytes.as_ptr(),
            module.bytes.len(),
            c"work.js".as_ptr(),
            error.as_mut_ptr(),
            error.len(),
        )
    };
    assert_eq!(
        status,
        EXACT_HERMES_OK,
        "{}",
        unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy()
    );
    let mut output = ExactBytesOut::default();
    let start = Instant::now();
    let status = unsafe {
        exact_hermes_call_export(
            runtime.0,
            b"run".as_ptr(),
            3,
            args.as_ptr(),
            args.len(),
            reply_tags
                .as_ref()
                .map_or(ptr::null(), |tags| tags.as_ptr()),
            &mut output,
            error.as_mut_ptr(),
            error.len(),
        )
    };
    assert_eq!(
        status,
        EXACT_HERMES_OK,
        "{}",
        unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy()
    );
    let bytes = output.as_slice();
    ALLOCATIONS.with(|count| count.set(Some(0)));
    let decoded = wire::decode_value(bytes, result);
    let elapsed = start.elapsed();
    let allocations = ALLOCATIONS.with(|count| count.replace(None).unwrap());
    assert_eq!(decoded.unwrap(), expected);
    drop(runtime);
    (work, allocations, bytes.len(), elapsed)
}

fn law(
    rows: usize,
    round_trip: bool,
    named: bool,
    diagnostics: bool,
    seed: u8,
) -> Result<(), Vec<String>> {
    let (work, allocations) = measure(rows, round_trip, named, diagnostics, seed);
    let inspected = if diagnostics { rows.min(32) } else { 0 };
    let failures = [
        ("property-name enumerations", work.names, 0),
        ("identifier creations", work.identifiers, FIELDS.len()),
        ("declared reads", work.reads, rows * FIELDS.len()),
        (
            "declared writes",
            work.writes,
            if round_trip { rows * FIELDS.len() } else { 0 },
        ),
        ("schema rows", work.schema_rows, 3),
        (
            "captured intrinsics",
            work.intrinsics,
            usize::from(diagnostics) + usize::from(round_trip),
        ),
        ("captured records", work.diagnostic_records, inspected),
        ("diagnostic scans", work.diagnostic_scans, inspected),
        (
            "diagnostic keys",
            work.diagnostic_keys,
            inspected * FIELDS.len(),
        ),
        ("Rust allocations", allocations, 2 * (rows + 1)),
    ]
    .into_iter()
    .filter(|(_, observed, limit)| observed != limit)
    .map(|(name, observed, limit)| format!("{name}: {observed}, expected {limit}"))
    .collect::<Vec<_>>();
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures)
    }
}

#[test]
fn records_only_allocate_their_values_and_share_identifiers_with_arguments() {
    for rows in [200, 2_000] {
        for round_trip in [false, true] {
            for diagnostics in [false, true] {
                law(rows, round_trip, false, diagnostics, 0).unwrap();
            }
        }
    }
}

#[test]
fn argument_records_set_up_writes_without_reply_diagnostics() {
    let signature = CallSignature {
        args: vec![Shape::List(Box::new(record(
            &FIELDS.map(|name| (name, Shape::Number)),
        )))],
        result: Some(Shape::Number),
    };
    for rows in [200, 2_000] {
        let (work, allocations, bytes, elapsed) = measure_call(
            "function run(rows) { return rows.length; }",
            Some(&signature),
            numeric_rows(rows),
            Value::Number(rows as f64),
            true,
            0,
        );
        assert_eq!((work.schema_rows, work.intrinsics), (3, 1));
        assert_eq!(
            (
                work.diagnostic_records,
                work.diagnostic_scans,
                work.diagnostic_keys
            ),
            (0, 0, 0)
        );
        assert_eq!((work.names, work.identifiers, work.reads), (0, 6, 0));
        assert_eq!(work.writes, rows * FIELDS.len());
        assert_eq!((allocations, bytes), (0, 9));
        eprintln!(
            "{rows} argument rows: {} writes, zero reply work, {:.3}ms",
            work.writes,
            elapsed.as_secs_f64() * 1000.0
        );
    }
}

#[test]
fn scalar_calls_register_no_schema_capture_no_intrinsics_and_scan_no_keys() {
    let signature = CallSignature {
        args: vec![Shape::Number],
        result: Some(Shape::Number),
    };
    let (work, allocations, bytes, elapsed) = measure_call(
        "function run(n) { return n + 1; }",
        Some(&signature),
        Value::Number(6.0),
        Value::Number(7.0),
        true,
        0,
    );
    assert_eq!(
        (
            work.schema_rows,
            work.intrinsics,
            work.diagnostic_records,
            work.diagnostic_scans,
            work.diagnostic_keys
        ),
        (0, 0, 0, 0, 0)
    );
    assert_eq!(
        (work.names, work.identifiers, work.reads, work.writes),
        (0, 0, 0, 0)
    );
    assert_eq!((allocations, bytes), (0, 9));
    eprintln!(
        "scalar call: zero record work, {:.3}ms",
        elapsed.as_secs_f64() * 1000.0
    );
}

#[test]
fn seeded_property_names_per_record_exceeds_the_law() {
    assert_eq!(
        law(2_000, false, false, true, 1).unwrap_err(),
        ["property-name enumerations: 2000, expected 0"]
    );
}

#[test]
fn seeded_identifiers_per_record_exceed_the_law() {
    assert_eq!(
        law(2_000, false, false, true, 2).unwrap_err(),
        ["identifier creations: 12000, expected 6"]
    );
}

#[test]
fn seeded_field_read_twice_exceeds_the_law() {
    assert_eq!(
        law(2_000, false, false, true, 3).unwrap_err(),
        ["declared reads: 14000, expected 12000"]
    );
}

#[test]
fn seeded_named_decoder_exceeds_the_allocation_law() {
    let failures = law(200, false, true, true, 0).unwrap_err();
    assert!(failures
        .iter()
        .any(|why| why.starts_with("Rust allocations: ")));
}
