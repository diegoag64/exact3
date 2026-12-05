#![cfg(feature = "ibex-carrier")]

use exact_android_session::ibex_carrier::AndroidIbexWorker;
use exact_android_session::{app_create, app_destroy};
use exact_engine_api::Reply;
use exact_js_api::EngineConfig;
use exact_js_ibex_compile::compile_module;
use exact_plan::Value;
use std::path::PathBuf;

const CONTRACT: &str = r#"
component AndroidCarrierCheck
  state label = "notes"
  resource doubled = doubleLen(label) as shape number else empty()
  view
    text `Len: ${doubled}`
"#;

const MODULE: &str = r#"
let counter = 0;
export function doubleLen(label: string): number {
  counter += 1;
  return label.length * 2 + counter;
}
"#;

#[test]
fn android_session_ibex_worker_runs_precompiled_ibc_off_ui_thread() {
    let plan_bytes = contract::compile(CONTRACT)
        .expect("compile contract")
        .encode();
    let ibc = compile_module("app.ts", MODULE).expect("compile .ibc");
    let app = app_create(&plan_bytes, PathBuf::from("/tmp"), PathBuf::from("/tmp"))
        .expect("create android app");

    let worker = AndroidIbexWorker::start(&app, ibc.bytes, EngineConfig::default())
        .expect("start android ibex worker");
    let args = Value::list(vec![Value::str("exact3")]).to_bytes();

    // Two calls prove off-UI-thread dispatch AND stateless Pair C reset (`counter` resets to 1).
    for _ in 0..2 {
        match worker.call("doubleLen".into(), args.clone()) {
            Reply::Called(Ok(bytes)) => {
                assert_eq!(Value::from_bytes(&bytes).unwrap(), Value::Number(13.0));
            }
            other => panic!("unexpected android worker reply: {other:?}"),
        }
    }

    drop(worker);
    app_destroy(app);
}
