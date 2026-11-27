use exact_js_conformance::{module, LocalHost};
use exact_js_syntax::Mode;
use exact_js_vm_api::{CallOutcome, JsRealm, Limits, Shape, Value};

#[test]
fn seeded_uri_codecs_validate_utf8_and_preserve_reserved_spelling() {
    let source = r#"
        export function check() {
            const sample = 'é𝄞,/=?#';
            if (new URIError('bad URI').message !== 'bad URI') return false;
            if (encodeURI(sample) !== '%C3%A9%F0%9D%84%9E,/=?#') return false;
            if (encodeURIComponent(sample) !== '%C3%A9%F0%9D%84%9E%2C%2F%3D%3F%23') return false;
            if (decodeURI('%C3%a9%2f%23%21') !== 'é%2f%23!') return false;
            if (decodeURIComponent('%C3%a9%2f%23%21') !== 'é/#!') return false;
            if (decodeURIComponent('\uD800').charCodeAt(0) !== 0xd800) return false;
            for (const bad of ['%E0%80%80', '%ED%A0%80', '%F4%90%80%80', '%2', '%AA', '%F0%9Dabc']) {
                try { decodeURIComponent(bad); return false; }
                catch (e) { if (!(e instanceof URIError)) return false; }
            }
            try { encodeURI('\uD800'); return false; }
            catch (e) { return e instanceof URIError; }
        }
    "#;
    let mut realm = module(source, Mode::Module, Limits::default()).unwrap();
    assert_eq!(
        realm.start_call("check", &[], &[], &Shape::Bool, &mut LocalHost),
        CallOutcome::Settled(Ok(Value::Bool(true)))
    );
}
