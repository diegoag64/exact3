//! Realm states that are legal under fuel schedule 6, each snapshotted and
//! restored under the limit that wrote it: a sparse handle table beside a
//! large buffer, and a realm charged to within a page of its limit. A legal
//! realm whose image is refused is a failure; every failure is reported in
//! one run, and the generator must produce its stated number of legal states.
use exact_js_compile::compile_and_verify;
use exact_js_syntax::Mode;
use exact_js_vm::Realm;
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

const SOURCE: &str = "let kept = null;
export function fill(n) {
    kept = [];
    for (let i = 0; i < n; i++) kept.push({i});
    return kept.length;
}
export function keepLast(n) {
    kept = kept.length ? [kept[kept.length - 1]] : [];
    return kept.length;
}
export function buffer(bytes) {
    const buffer = new ArrayBuffer(bytes);
    kept.push(buffer);
    return buffer.byteLength;
}";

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

fn limits(mib: usize) -> Limits {
    Limits {
        heap_bytes: mib << 20,
        call_fuel: 1 << 36,
        task_fuel: 1 << 36,
        ..Default::default()
    }
}

/// Keep the last object and add buffers until less than a page of the
/// requested headroom remains. Every generated realm must be admitted.
fn state(mib: usize, population: usize, room: usize) -> Result<Realm, Failure> {
    let (_, code) = compile_and_verify::<Realm>(SOURCE, Mode::Module, &Default::default()).unwrap();
    let mut realm = Realm::with_builtins(
        limits(mib),
        Default::default(),
        &exact_js_typed_arrays::TypedArrays,
    );
    realm.load(code).unwrap();
    assert_eq!(
        call(&mut realm, "fill", population as f64)?,
        Value::Number(population as f64)
    );
    call(&mut realm, "keepLast", 0.0)?;
    call(&mut realm, "buffer", 16384.0)?;
    loop {
        let remaining = (mib << 20) - realm.charged_bytes();
        let free = remaining.saturating_sub(room);
        if free < 16384 {
            break;
        }
        let bytes = (free / 4) as f64;
        assert_eq!(call(&mut realm, "buffer", bytes)?, Value::Number(bytes));
    }
    Ok(realm)
}

#[test]
fn every_legal_image_restores_under_the_limit_that_wrote_it() {
    let mut legal = 0;
    let mut failures = vec![];
    for mib in [16, 64] {
        for population in [0, 20_000, 100_000] {
            for room in [256, 4096, 65_536] {
                let realm = match state(mib, population, room) {
                    Ok(realm) => realm,
                    Err(why) => {
                        failures.push(format!(
                            "{mib} MiB, {population} made, {room} free: generation failed: {why:?}"
                        ));
                        continue;
                    }
                };
                legal += 1;
                let charged = realm.charged_bytes();
                let image = Realm::encode_snapshot(&realm.snapshot().unwrap());
                match realm.restore_in_session(&image, limits(mib), None) {
                    Ok(restored) if restored.charged_bytes() == charged => {
                        if Realm::encode_snapshot(&restored.snapshot().unwrap()).digest != image.digest {
                            failures.push(format!("{mib} MiB, {population} made, {room} free: restored image changed"));
                        }
                    }
                    Ok(restored) => failures.push(format!(
                        "{mib} MiB, {population} made, {room} free: charged {charged}, restored {}",
                        restored.charged_bytes()
                    )),
                    Err(why) => failures.push(format!(
                        "{mib} MiB, {population} made, {room} free, charged {charged}: refused {why:?}"
                    )),
                }
            }
        }
    }
    eprintln!(
        "{legal} legal states, {} refused or changed",
        failures.len()
    );
    assert_eq!(legal, 18, "{}", failures.join("\n"));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
