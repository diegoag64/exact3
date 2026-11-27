//! Module records follow the specification where a bundled program can
//! observe them: a failed cycle caches its error for every member, one
//! rejected dependency rejects its importer while another is pending, a
//! dynamic import links its whole graph before any body runs, direct host
//! exports keep their module's cached error, and enumerable namespace keys
//! respect uninitialised bindings.
use exact_js_compile::compile_graph;
use exact_js_syntax::modules::{link, Source};
use exact_js_vm::Realm;
use exact_js_vm_api::*;

struct Local;
impl Host for Local {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        panic!("unexpected host post");
    }
    fn call_sync(&mut self, _: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        panic!("unexpected synchronous host call");
    }
}

fn artifact(text: &str, sources: &[(&str, &str)], direct: &[&str]) -> Result<Vec<u8>, String> {
    let graph = link("main.js", text, &Default::default(), |_, name| {
        let name = name.strip_prefix("./")?;
        let text = if name == "main.js" {
            text
        } else {
            sources.iter().find(|(part, _)| part == &name)?.1
        };
        Some(Source {
            name: name.into(),
            text: text.into(),
        })
    })
    .map_err(|e| format!("{e:?}"))?;
    Ok(compile_graph(&graph, direct)
        .map_err(|e| format!("{e:?}"))?
        .encode())
}

fn load(text: &str, sources: &[(&str, &str)], direct: &[&str]) -> Realm {
    let bytes = artifact(text, sources, direct).unwrap();
    let mut realm = Realm::new(Limits::default(), SessionInputs::default());
    realm.load(Realm::verify_bytecode(&bytes).unwrap()).unwrap();
    realm
}

fn text(realm: &mut Realm, export: &str) -> CallOutcome {
    realm.start_call(export, &[], &[], &Shape::String, &mut Local)
}

fn answer(s: &str) -> CallOutcome {
    CallOutcome::Settled(Ok(Value::str(s)))
}

#[test]
fn seeded_a_failed_cycle_caches_its_error_for_every_member() {
    let mut realm = load(
        "export function go() {
            return import('./a.js').then(() => 'a ok', first =>
                import('./b.js').then(() => 'b ok', again => again === first ? 'same' : 'other'));
        }",
        &[
            ("a.js", "import './b.js'; throw new Error('boom');"),
            ("b.js", "import './a.js'; export const b = 1;"),
        ],
        &[],
    );
    assert_eq!(text(&mut realm, "go"), answer("same"));
}

#[test]
fn seeded_one_rejected_dependency_rejects_while_another_is_pending() {
    let mut realm = load(
        "export function go() {
            return import('./m.js').then(() => 'ok', e => e.message);
        }",
        &[
            ("m.js", "import './p.js'; import './q.js';"),
            ("p.js", "await new Promise(() => {});"),
            ("q.js", "await 0; throw new Error('q');"),
        ],
        &[],
    );
    assert_eq!(text(&mut realm, "go"), answer("q"));
}

#[test]
fn seeded_a_dynamic_import_links_before_any_body_runs() {
    let mut realm = load(
        "export function go() {
            return import('./t.js').then(() => 'ok',
                e => (e instanceof SyntaxError) + ':' + (globalThis.sideRan === true));
        }",
        &[
            ("t.js", "import './side.js'; import './bad.js';"),
            (
                "side.js",
                "globalThis.sideRan = true; export const value = 1;",
            ),
            ("bad.js", "import {missing} from './side.js';"),
        ],
        &[],
    );
    assert_eq!(text(&mut realm, "go"), answer("true:false"));
    assert_eq!(text(&mut realm, "go"), answer("true:false"));
}

#[test]
fn seeded_direct_exports_are_initialized_functions_that_keep_the_cached_error() {
    let refused = artifact("export let x = 1;", &[], &["x"]).unwrap_err();
    assert!(
        refused.contains("top-level function declaration"),
        "{refused}"
    );
    let mut realm = load(
        "export function f() { return 'called'; }
         export function run() { return 'run'; }
         throw new Error('init');",
        &[],
        &["f"],
    );
    assert!(matches!(
        text(&mut realm, "run"),
        CallOutcome::Settled(Err(_))
    ));
    let outcome = text(&mut realm, "f");
    let CallOutcome::Settled(Err(Failure::Thrown(thrown))) = outcome else {
        panic!("a direct export of a failed module answered {outcome:?}");
    };
    assert_eq!(thrown.text, "Error: init");
    let mut healthy = load(
        "export function f() { return 'called'; }
         export function run() { return 'run'; }",
        &[],
        &["f"],
    );
    assert_eq!(text(&mut healthy, "run"), answer("run"));
    assert_eq!(text(&mut healthy, "f"), answer("called"));
}

#[test]
fn seeded_enumerable_namespace_keys_respect_uninitialized_bindings() {
    let mut realm = load(
        "import {keys, names, has, member} from './a.js';
         export let later = 1;
         export function result() { return [keys, names, has, member].join(); }",
        &[(
            "a.js",
            "import * as ns from './main.js';
             const probe = f => { try { return f(); } catch (e) { return e instanceof ReferenceError ? 'reference' : 'other'; } };
             export const keys = probe(() => Object.keys(ns).join('/'));
             export const names = probe(() => Reflect.ownKeys(ns).length);
             export const has = probe(() => 'later' in ns);
             export const member = probe(() => ns.later);",
        )],
        &[],
    );
    assert_eq!(
        text(&mut realm, "result"),
        answer("reference,3,true,reference")
    );
}
