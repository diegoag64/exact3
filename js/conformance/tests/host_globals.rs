#![forbid(unsafe_code)]
use exact_js_conformance::{Case, Expect};

#[test]
fn seeded_absent_host_globals_use_javascript_lookup() {
    Case {
        body: r#"
            const {process: processProperty} = globalThis;
            function isBrowser() { return typeof window === 'object'; }
            const locale = isBrowser() ? window.navigator.language : 'en';
            return locale === 'en' && processProperty === undefined &&
                globalThis.process === undefined && !('process' in globalThis) &&
                typeof process === 'undefined';
        "#,
        expect: Expect::Truth,
    }
    .run()
    .unwrap();
    for body in ["return process.env;", "return globalThis.process.env;"] {
        Case {
            body,
            expect: Expect::Runtime(if body.contains("globalThis") {
                "TypeError"
            } else {
                "ReferenceError"
            }),
        }
        .run()
        .unwrap();
    }
}
