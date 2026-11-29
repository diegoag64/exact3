//! The counted loop that sums a byte view, as the compiler emits it with its
//! locals read in place, is still summed by the realm in one dispatch: the
//! answer and the fuel equal those of the same loop over an ordinary array,
//! which no reduction takes, at 1,024 and 8,192 bytes. The development build
//! also reads the reduction counter: the reduction runs on the view and not
//! on the array. The release build has no counter and asserts no path.
use exact_js_compile::compile_artifact;
use exact_js_syntax::Mode;
use exact_js_typed_arrays::TypedArrays;
use exact_js_vm::{verify_with_units, Realm};
use exact_js_vm_api::*;

struct Quiet;
impl Host for Quiet {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        unreachable!()
    }
    fn call_sync(&mut self, _: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        unreachable!()
    }
}

#[test]
fn the_in_place_counted_loop_still_reduces_with_the_same_fuel() {
    for n in [1024usize, 8192] {
        let mut readings = vec![];
        for view in [
            "new Uint8Array(8192).fill(3)",
            "[]; for (let i = 0; i < 8192; i++) view.push(3)",
        ] {
            let source = format!(
                "const view = {view};
export function main(n) {{ const a = view; let sum = 0; for (let i = 0; i < n; i++) sum += a[i]; return sum; }}"
            );
            let module =
                exact_js_syntax::parse(&source, Mode::Module, &Default::default()).unwrap();
            let artifact = compile_artifact(&module).unwrap();
            let code = verify_with_units(&artifact.encode(), artifact.required_units).unwrap();
            let limits = Limits {
                call_fuel: 1 << 32,
                ..Default::default()
            };
            let mut realm = Realm::with_builtins(limits, Default::default(), &TypedArrays);
            realm.load(code).unwrap();
            let run = |realm: &mut Realm, n: usize| {
                realm.start_call(
                    "main",
                    &[Value::Number(n as f64)],
                    &[Shape::Number],
                    &Shape::Number,
                    &mut Quiet,
                )
            };
            run(&mut realm, 0);
            let before = realm.fuel_spent();
            #[cfg(debug_assertions)]
            realm.reset_counts();
            let answer = run(&mut realm, n);
            let fuel = realm.fuel_spent() - before;
            #[cfg(debug_assertions)]
            let reductions = Some(realm.counts().reductions.get());
            #[cfg(not(debug_assertions))]
            let reductions: Option<u64> = None;
            eprintln!("{view} {n}: {answer:?}, fuel {fuel}, {reductions:?} reductions");
            assert_eq!(
                answer,
                CallOutcome::Settled(Ok(Value::Number(3.0 * n as f64)))
            );
            readings.push((fuel, reductions));
        }
        assert_eq!(readings[0].0, readings[1].0, "{n}: fuel");
        if let (Some(view), Some(array)) = (readings[0].1, readings[1].1) {
            assert!(view >= 1 && array == 0, "{n}: {readings:?}");
        }
    }
}
