#![cfg(feature = "ibex-carrier")]

use exact_apple_session::ibex_carrier::{
    exact_ibex_carrier_call, exact_ibex_carrier_create, exact_ibex_carrier_error,
    exact_ibex_carrier_free, AppleIbexCarrier,
};
use exact_engine_api::Reply;
use exact_js_api::EngineConfig;
use exact_js_ibex_compile::compile_module;
use exact_plan::Value;

const CONTRACT: &str = r#"
component AppleCarrierCheck
  state text = "hello"
  resource count = countChars(text) as shape number else empty()
  view
    text `Count: ${count}`
"#;

const MODULE: &str = r#"
export function countChars(text: string): number {
  if (text === "spin") {
    while (true) {}
  }
  return text.length * 2;
}
"#;

#[test]
fn apple_session_ibex_carrier_executes_precompiled_ibc_and_recovers_from_timeout() {
    let plan_bytes = contract::compile(CONTRACT)
        .expect("compile contract")
        .encode();
    let ibc = compile_module("app.ts", MODULE).expect("compile .ibc");

    // 1. Rust session-owned API + Pair C template bursts + timeout containment recovery.
    let cfg = EngineConfig {
        runaway_timeout_ms: 40,
        ..EngineConfig::default()
    };
    let mut carrier =
        AppleIbexCarrier::open(&plan_bytes, ibc.bytes.clone(), cfg).expect("open apple carrier");
    let args = Value::list(vec![Value::str("exact")]).to_bytes();
    match carrier.call("countChars", &args) {
        Reply::Called(Ok(bytes)) => {
            assert_eq!(Value::from_bytes(&bytes).unwrap(), Value::Number(10.0));
        }
        other => panic!("unexpected reply: {other:?}"),
    }

    let spin_args = Value::list(vec![Value::str("spin")]).to_bytes();
    match carrier.call("countChars", &spin_args) {
        Reply::Called(Err(failure)) => {
            assert!(
                failure.message.contains("time") || failure.message.contains("timeout"),
                "expected timeout fault, got: {}",
                failure.message
            );
        }
        other => panic!("expected timeout refusal, got {other:?}"),
    }

    // Subsequent call automatically replaces the retired runtime and succeeds.
    match carrier.call("countChars", &args) {
        Reply::Called(Ok(bytes)) => {
            assert_eq!(Value::from_bytes(&bytes).unwrap(), Value::Number(10.0));
        }
        other => panic!("expected post-timeout recovery, got {other:?}"),
    }

    // 2. C-ABI entrypoints used by Swift/Obj-C hosts.
    unsafe {
        let handle = exact_ibex_carrier_create(
            plan_bytes.as_ptr(),
            plan_bytes.len(),
            ibc.bytes.as_ptr(),
            ibc.bytes.len(),
        );
        assert!(!handle.is_null());
        let src = b"countChars";
        let mut out_ptr: *const u8 = std::ptr::null();
        let mut out_len: usize = 0;
        let ok = exact_ibex_carrier_call(
            handle,
            src.as_ptr(),
            src.len(),
            args.as_ptr(),
            args.len(),
            &mut out_ptr,
            &mut out_len,
        );
        assert!(ok, "expected C-ABI ibex call to succeed");
        let reply_bytes = std::slice::from_raw_parts(out_ptr, out_len);
        assert_eq!(Value::from_bytes(reply_bytes).unwrap(), Value::Number(10.0));

        let bad_src = b"missingExport";
        let ok_bad = exact_ibex_carrier_call(
            handle,
            bad_src.as_ptr(),
            bad_src.len(),
            args.as_ptr(),
            args.len(),
            &mut out_ptr,
            &mut out_len,
        );
        assert!(!ok_bad);
        let mut err_len = 0;
        let err_ptr = exact_ibex_carrier_error(handle, &mut err_len);
        let err_msg = std::str::from_utf8(std::slice::from_raw_parts(err_ptr, err_len)).unwrap();
        assert!(
            err_msg.contains("missingExport"),
            "unexpected error: {err_msg}"
        );
        exact_ibex_carrier_free(handle);
    }
}
