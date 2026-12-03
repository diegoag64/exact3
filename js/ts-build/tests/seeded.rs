//! W1 seeded failures and W10 cost-law tests for `exact-js-ts-build`.
//!
//! Runs with zero external tool binaries so `cargo test -p exact-js-ts-build seeded_`
//! always verifies every admission, origin-attribution, refusal, and cost invariant.

use exact_js_admit::{admit_source, GrantedCapabilities, ModuleOrigin};
use exact_js_prelude::check_forbidden_globals;
use exact_js_ts_build::{
    admit_bundle_with_origins, AdmitCounts, Tools, FETCH_TOOLS_COMMAND, TOOLS_DIR_ENV,
};
use std::time::Instant;

fn simple_sourcemap(sources: &[&str], line_source_indices: &[Option<usize>]) -> String {
    let mut mappings = String::new();
    let mut prev_src: i64 = 0;
    for (idx, src_opt) in line_source_indices.iter().enumerate() {
        if idx > 0 {
            mappings.push(';');
        }
        if let Some(src_idx) = src_opt {
            // Segment: [gen_col=0, src_delta, orig_line_delta=0, orig_col_delta=0]
            let delta = (*src_idx as i64) - prev_src;
            prev_src = *src_idx as i64;
            mappings.push('A'); // gen_col 0
            mappings.push_str(&encode_vlq(delta));
            mappings.push('A'); // orig_line 0
            mappings.push('A'); // orig_col 0
        }
    }
    serde_json::json!({
        "version": 3,
        "sources": sources,
        "mappings": mappings
    })
    .to_string()
}

fn encode_vlq(value: i64) -> String {
    const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut v = if value < 0 {
        ((-value) << 1) | 1
    } else {
        value << 1
    };
    let mut out = String::new();
    loop {
        let mut digit = (v & 31) as usize;
        v >>= 5;
        if v > 0 {
            digit |= 32;
        }
        out.push(B64[digit] as char);
        if v == 0 {
            break;
        }
    }
    out
}

#[test]
fn seeded_admission_bypass_is_refused() {
    let bad_bundle = "export function readHost() {\n  return window.location.href;\n}\n";
    let smap = simple_sourcemap(&["app.ts"], &[Some(0), Some(0), Some(0)]);

    // Real path refuses unguarded window.location in app-authored code.
    let err = admit_bundle_with_origins(
        bad_bundle,
        &smap,
        &["app.ts"],
        GrantedCapabilities::default(),
    )
    .expect_err("real admission must refuse unguarded window.location");
    assert_eq!(err.code(), "contract-ts-admission");
    assert!(err.to_string().contains("window"), "{err}");

    // Seeded mutation: bypassing admission lets unguarded window leak through,
    // which the acceptance predicate (`check_forbidden_globals`) refuses.
    let seeded_bypass_output = bad_bundle;
    assert!(
        check_forbidden_globals(seeded_bypass_output).is_err(),
        "acceptance check must refuse bypassed unguarded global"
    );
}

#[test]
fn seeded_unmapped_code_between_dependency_lines_stays_strict() {
    let bundle = "function before() { return 1 }\n\
                  export function readHost() { return window.location.href }\n\
                  function after() { return 2 }\n";
    let map = simple_sourcemap(&["node_modules/pkg/index.mjs"], &[Some(0), None, Some(0)]);
    let err = admit_bundle_with_origins(
        bundle,
        &map,
        &["node_modules/pkg/index.mjs"],
        Default::default(),
    )
    .unwrap_err();
    assert_eq!(err.code(), "contract-ts-admission");
    assert!(
        err.message.contains("`window` in app at bundle line 2"),
        "{err}"
    );
}

#[test]
fn seeded_malformed_source_map_refuses() {
    let valid = simple_sourcemap(&["app.ts"], &[Some(0)]);
    for bad in ["!", "g", "A,", "AA", "ACAA", "AAAA;;!"] {
        let map = valid.replace("AAAA", bad);
        let err = admit_bundle_with_origins(
            "export const a = 1;\n",
            &map,
            &["app.ts"],
            Default::default(),
        )
        .expect_err("malformed mapping must refuse");
        assert_eq!(err.code(), "contract-ts-bundle", "{bad}");
    }
}

#[test]
fn seeded_intl_witnesses_are_references() {
    for (expression, expected) in [
        ("/Intl/.test(text)", false),
        ("Intl.DateTimeFormat().format(1)", true),
    ] {
        let code = format!("export function read(text) {{ return {expression}; }}\n");
        let map = simple_sourcemap(&["app.ts"], &[Some(0)]);
        let (_, uses_intl, _) =
            admit_bundle_with_origins(&code, &map, &["app.ts"], Default::default()).unwrap();
        assert_eq!(uses_intl, expected, "{expression}");
    }
}

#[test]
fn seeded_origin_attribution_separates_app_and_node_modules() {
    let bundle = concat!(
        "function depWidth() {\n",
        "  return window.innerWidth;\n",
        "}\n",
        "export function answer() {\n",
        "  return typeof window !== \"undefined\" ? 1 : 0;\n",
        "}\n",
    );
    let smap = simple_sourcemap(
        &["node_modules/pkg/index.mjs", "app.ts"],
        &[Some(0), Some(0), Some(0), Some(1), Some(1), Some(1)],
    );

    let (admitted, uses_intl, _counts) = admit_bundle_with_origins(
        bundle,
        &smap,
        &["node_modules/pkg/index.mjs", "app.ts"],
        GrantedCapabilities::default(),
    )
    .expect("node_modules in-function window rewrites to lazy trap");
    assert!(!uses_intl);
    assert!(admitted.contains("ExactForbiddenGlobalError(\"window\")"));
    assert!(check_forbidden_globals(&admitted).is_ok());

    // Seeded mutation 1: top-level window in node_modules is still build-refused (LLP 1192 D3).
    let top_level_dep = "const w = window.location;\nexport function f() { return 1; }\n";
    let top_smap = simple_sourcemap(
        &["node_modules/pkg/index.mjs", "app.ts"],
        &[Some(0), Some(1)],
    );
    let err = admit_bundle_with_origins(
        top_level_dep,
        &top_smap,
        &["node_modules/pkg/index.mjs", "app.ts"],
        GrantedCapabilities::default(),
    )
    .expect_err("top-level window in node_modules must be refused");
    assert_eq!(err.code(), "contract-ts-admission");

    // Seeded mutation 2: misattributing dep lines as app-authored refuses the valid lazy trap.
    let wrong_smap = simple_sourcemap(
        &["app.ts"],
        &[Some(0), Some(0), Some(0), Some(0), Some(0), Some(0)],
    );
    let err2 = admit_bundle_with_origins(
        bundle,
        &wrong_smap,
        &["app.ts"],
        GrantedCapabilities::default(),
    )
    .expect_err("app-authored in-function window must be refused");
    assert_eq!(err2.code(), "contract-ts-admission");
}

#[test]
fn seeded_authored_strings_cannot_spoof_origin_or_intl() {
    // Authored string contains fake `// node_modules/...` marker and `"Intl.NumberFormat"`.
    // Origin MUST come from structured source map (never text search), and Intl scan must
    // ignore string literals and comments.
    let clean_bundle = concat!(
        "export function banner() {\n",
        "  // Intl.DateTimeFormat comment\n",
        "  const fake = \"// node_modules/fake/index.js\\nIntl.NumberFormat\";\n",
        "  return fake;\n",
        "}\n",
    );
    let smap = simple_sourcemap(&["app.ts"], &[Some(0); 5]);
    let (_admitted, uses_intl, _) = admit_bundle_with_origins(
        clean_bundle,
        &smap,
        &["app.ts"],
        GrantedCapabilities::default(),
    )
    .expect("clean authored strings must pass");
    assert!(
        !uses_intl,
        "string literal / comment mentioning Intl must not set uses_intl"
    );

    // Even if authored string says `// node_modules/pkg/index.js`, an unguarded `window`
    // after it in app.ts is still attributed to `app` and refused.
    let spoof_bundle = concat!(
        "export function spoof() {\n",
        "  const marker = \"// node_modules/pkg/index.js\";\n",
        "  return marker + window.location.href;\n",
        "}\n",
    );
    let smap2 = simple_sourcemap(&["app.ts"], &[Some(0); 4]);
    let err = admit_bundle_with_origins(
        spoof_bundle,
        &smap2,
        &["app.ts"],
        GrantedCapabilities::default(),
    )
    .expect_err("fake node_modules marker in string must not weaken app admission");
    assert_eq!(err.code(), "contract-ts-admission");

    // Real Intl identifier sets uses_intl = true.
    let intl_bundle =
        "export function fmt(n) {\n  return new Intl.NumberFormat(\"en-US\").format(n);\n}\n";
    let smap3 = simple_sourcemap(&["app.ts"], &[Some(0); 3]);
    let (_admitted, uses_intl, _) = admit_bundle_with_origins(
        intl_bundle,
        &smap3,
        &["app.ts"],
        GrantedCapabilities::default(),
    )
    .expect("real Intl call must pass");
    assert!(uses_intl, "real Intl reference must set uses_intl = true");
}

#[test]
fn seeded_tools_missing_refusal_names_fetch_command() {
    let dir = tempfile::tempdir().unwrap();
    let err = Tools::resolve_in(dir.path()).unwrap_err();
    assert_eq!(err.code(), "contract-ts-tools-missing");
    let msg = err.to_string();
    assert!(msg.contains(TOOLS_DIR_ENV), "{msg}");
    assert!(msg.contains(FETCH_TOOLS_COMMAND), "{msg}");

    // Seed with only bundler present (checker still missing) -> must still refuse.
    std::fs::create_dir_all(dir.path().join("bin")).unwrap();
    std::fs::write(dir.path().join("bin").join("esbuild"), b"").unwrap();
    let err2 = Tools::resolve_in(dir.path()).unwrap_err();
    assert_eq!(err2.code(), "contract-ts-tools-missing");
    assert!(err2.to_string().contains("tsc"), "{err2}");
}

fn assert_admit_cost_law(
    counts: AdmitCounts,
    bundle_bytes: usize,
    line_count: usize,
    origin_transitions: usize,
) -> Result<(), String> {
    if counts.sourcemap_lines > line_count {
        return Err(format!(
            "sourcemap_lines {} > line_count {}",
            counts.sourcemap_lines, line_count
        ));
    }
    if counts.admit_segments > origin_transitions {
        return Err(format!(
            "admit_segments {} > origin_transitions {}",
            counts.admit_segments, origin_transitions
        ));
    }
    if counts.admit_bytes > bundle_bytes {
        return Err(format!(
            "admit_bytes {} > bundle_bytes {}",
            counts.admit_bytes, bundle_bytes
        ));
    }
    if counts.prelude_bytes > bundle_bytes {
        return Err(format!(
            "prelude_bytes {} > bundle_bytes {}",
            counts.prelude_bytes, bundle_bytes
        ));
    }
    if counts.intl_bytes > bundle_bytes {
        return Err(format!(
            "intl_bytes {} > bundle_bytes {}",
            counts.intl_bytes, bundle_bytes
        ));
    }
    Ok(())
}

fn synth_two_origin_bundle(fn_count: usize) -> (String, String, usize) {
    let mut bundle = String::new();
    let mut line_origins = Vec::new();
    for i in 0..fn_count {
        bundle.push_str(&format!("function dep_{i}(x) {{ return x + {i}; }}\n"));
        line_origins.push(Some(0));
    }
    for i in 0..fn_count {
        bundle.push_str(&format!(
            "export function app_{i}(x) {{ return dep_{i}(x) * 2; }}\n"
        ));
        line_origins.push(Some(1));
    }
    let lines = line_origins.len();
    let smap = simple_sourcemap(&["node_modules/lib/index.mjs", "app.ts"], &line_origins);
    (bundle, smap, lines)
}

/// Seeded W10 excess-work implementation: runs `admit_source` once per line over the whole prefix.
fn seeded_excess_per_line_admit(bundle: &str) -> AdmitCounts {
    let mut counts = AdmitCounts::default();
    let mut prefix_len = 0usize;
    for line in bundle.lines() {
        prefix_len += line.len() + 1;
        let _ = admit_source(
            &bundle[..prefix_len.min(bundle.len())],
            ModuleOrigin::AppAuthored,
            GrantedCapabilities::default(),
        );
        counts.sourcemap_lines += 1;
        counts.admit_segments += 1;
        counts.admit_bytes += prefix_len.min(bundle.len());
    }
    counts
}

#[test]
fn seeded_w10_linear_admission_cost_law_and_excess_work_refused() {
    // Test at two sizes 16x apart (16 vs 256 functions per origin = 32 vs 512 lines).
    for n in [16usize, 256usize] {
        let (bundle, smap, lines) = synth_two_origin_bundle(n);
        let t0 = Instant::now();
        let (_out, _intl, counts) = admit_bundle_with_origins(
            &bundle,
            &smap,
            &["node_modules/lib/index.mjs", "app.ts"],
            GrantedCapabilities::default(),
        )
        .expect("synthetic bundle must admit");
        let elapsed_us = t0.elapsed().as_micros();
        eprintln!(
            "W10 admit N={n} lines={lines} bytes={} segments={} admit_bytes={} time_us={elapsed_us}",
            bundle.len(),
            counts.admit_segments,
            counts.admit_bytes
        );
        assert_admit_cost_law(counts, bundle.len(), lines, 2)
            .expect("real admission must satisfy linear W10 cost law");

        // Same check must refuse the seeded per-line quadratic rescan implementation.
        let excess = seeded_excess_per_line_admit(&bundle);
        assert!(
            assert_admit_cost_law(excess, bundle.len(), lines, 2).is_err(),
            "W10 check must refuse seeded excess-work implementation at N={n}"
        );
    }
}
