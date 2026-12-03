use exact_js_ts_build::{build, BuildMode, BuildRequest, Tools};
use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use std::path::Path;

extern crate self as exact_hermes_sys;
const HERMESC_PATH: &str = match option_env!("EXACT_TS_TEST_HERMESC") {
    Some(path) => path,
    None => "",
};

#[path = "../../hermes/src/lower.rs"]
mod lower;

#[test]
fn corpus_bundle_lowers_to_a_hostless_hermes_script() {
    let tools = match Tools::resolve() {
        Ok(tools) => tools,
        Err(err) => {
            eprintln!("SKIP: {err}");
            return;
        }
    };
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web-fixture/data");
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let bundle = build(
        &tools,
        &BuildRequest {
            app_dir: &dir,
            entry_file: "app.ts",
            contract_dts: &contract::typescript(&plan).unwrap(),
            expected_sources: &["countLetters".into()],
            dep_root: None,
            grants: Default::default(),
            mode: BuildMode::Release,
        },
    )
    .unwrap();
    let wrapper = lower::wrap_module_for_hermes(&bundle.bundle_mjs);
    let arena = Allocator::default();
    let parsed = Parser::new(&arena, &wrapper, SourceType::script()).parse();
    assert!(
        parsed.diagnostics.is_empty(),
        "{:?}\n{wrapper}",
        parsed.diagnostics
    );
    assert!(!parsed.module_record.has_module_syntax, "{wrapper}");
    assert!(
        wrapper.contains("globalThis.__exact_exports = { countLetters: countLetters };"),
        "{wrapper}"
    );
    if !HERMESC_PATH.is_empty() {
        let bytecode = lower::compile_script_to_hbc("app.bundle.mjs", &wrapper).unwrap();
        assert!(!bytecode.is_empty());
    }
}
