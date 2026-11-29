#![forbid(unsafe_code)]
use exact_js_syntax::{modules::link, Options};

#[test]
fn seeded_missing_platform_globals_name_the_binding_and_unit_at_build() {
    for (name, module) in [
        ("setTimeout", "exact:timers"),
        ("fetch", "exact:fetch"),
        ("setInterval", "exact:intervals"),
        ("AbortController", "exact:abort"),
        ("Request", "exact:request"),
        ("atob", "exact:base64"),
        ("btoa", "exact:base64"),
        ("performance", "exact:performance"),
        ("crypto", "exact:crypto"),
    ] {
        let source = format!("export function f(){{return {name}}}");
        let errors = link("app.ts", &source, &Options::default(), |_, _| None)
            .err()
            .unwrap_or_else(|| panic!("{name} reached execution without a unit"));
        assert!(
            errors.iter().any(|d| d.code == "s2.platform-unit"
                && d.message.contains(name)
                && d.message.contains(module)
                && &source[d.start_offset as usize..d.end_offset as usize] == name),
            "{errors:?}"
        );
        let local = format!("export function f({name}:number){{return {name}}}");
        assert!(link("app.ts", &local, &Options::default(), |_, _| None).is_ok());
    }
}

#[test]
fn typeof_platform_probes_in_an_imported_library_select_no_adapter() {
    use exact_js_syntax::modules::Source;
    let entry = Source {
        name: "entry.ts".into(),
        text: "export { probe } from './lib.js'".into(),
    };
    for units in [0, BuiltinUnit::Performance as u32] {
        let manifest = exact_js_bridge::Manifest {
            units,
            ..Default::default()
        };
        let mut host = HostLog::default();
        let mut realm = exact_js_authoring::start(&manifest, &entry, |_, path| Some(Source {
            name: path.into(),
            text: "export function probe(){return [typeof performance, typeof (globalThis.performance), typeof globalThis['performance'], typeof globalThis?.performance].join(',')}".into()
        }), Default::default(), Default::default(), &mut host).unwrap().realm;
        assert_eq!(realm.required_units() & BuiltinUnit::Performance as u32, 0);
        assert_eq!(
            realm.start_call("probe", &[], &[], &Shape::String, &mut host),
            CallOutcome::Settled(Ok(Value::str("undefined,undefined,undefined,undefined")))
        );
    }
    let mixed =
        "export function f(){return typeof performance === 'undefined' ? 0 : performance.now()}";
    let errors = link("entry.ts", mixed, &Options::default(), |_, _| None)
        .err()
        .unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors[0].start_offset as usize,
        mixed.rfind("performance").unwrap()
    );
}

use exact_js_vm::{verify_with_units, Realm};
use exact_js_vm_api::*;
#[derive(Default)]
struct HostLog(Vec<(RequestId, u32, Vec<HostArg>)>);
impl Host for HostLog {
    fn post(&mut self, id: RequestId, op: u32, args: Vec<HostArg>) {
        self.0.push((id, op, args))
    }
    fn call_sync(&mut self, _: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        panic!("unexpected sync call")
    }
}
fn installed(source: &str, grant: BuiltinUnit, seed: u8) -> Realm {
    use exact_js_syntax::modules::{link_with_prelude, Source};
    let units: Vec<_> = exact_js_platform::selected(grant as u32).collect();
    let imports = units
        .iter()
        .map(|u| format!("import {:?};\n", u.module))
        .collect::<String>();
    let options = Options {
        platform_units: units.iter().fold(0, |mask, u| mask | u.bit as u32),
        ..Default::default()
    };
    let graph = link_with_prelude("app.ts", source, &imports, &options, |_, path| {
        units.iter().find(|u| u.module == path).map(|u| Source {
            name: path.into(),
            text: u.source.into(),
        })
    })
    .unwrap();
    let entries: Vec<_> = units
        .iter()
        .flat_map(|u| u.entries.iter().copied())
        .collect();
    let (p, _) = exact_js_compile::compile_graph_with_provenance(&graph, &entries).unwrap();
    let mut r = Realm::with_builtins(
        Limits::default(),
        SessionInputs {
            random_seed: [seed; 32],
            clock_ms: 100,
            ..Default::default()
        },
        &exact_js_typed_arrays::TypedArrays,
    );
    r.load(verify_with_units(&p.encode(), p.required_units).unwrap())
        .unwrap();
    assert_eq!(
        r.start_call("__init__", &[], &[], &Shape::Unit, &mut HostLog::default()),
        CallOutcome::Settled(Ok(Value::Unit))
    );
    r
}
#[test]
fn seeded_base64_checks_padding_alphabet_and_byte_characters() {
    let mut r=installed("export function f(){let errors=0;for(const bad of ['A','a=b=','AA=!', 'AA===']){try{atob(bad)}catch(e){errors++}}try{btoa('✓')}catch(e){errors++}return errors===5 && btoa('abc')==='YWJj' && btoa('ÿ')==='/w==' && atob(' /w = = ')==='ÿ' && atob('YWI')==='ab'}",BuiltinUnit::Base64,0);
    assert_eq!(
        r.start_call("f", &[], &[], &Shape::Bool, &mut HostLog::default()),
        CallOutcome::Settled(Ok(Value::Bool(true)))
    );
}
#[test]
fn seeded_performance_reads_elapsed_session_time() {
    let manifest = exact_js_bridge::Manifest {
        units: BuiltinUnit::Performance as u32,
        ..Default::default()
    };
    let entry = exact_js_syntax::modules::Source {
        name: "app.ts".into(),
        text: "export function now(){return performance.now()} export function origin(){return performance.timeOrigin}".into(),
    };
    let bytes = exact_js_authoring::bundle(&manifest, &entry, |_, _| None).unwrap();
    let code = verify_with_units(&bytes, manifest.grants()).unwrap();
    let image = Realm::build_launch_snapshot(code, Default::default()).unwrap();
    for (first, ms) in [("now", 0), ("origin", 150)] {
        let inputs = SessionInputs {
            clock_ms: -100,
            ..Default::default()
        };
        let mut r = Realm::from_launch_snapshot(&image, Limits::default(), inputs).unwrap();
        let read = |r: &mut Realm, name| {
            r.start_call(name, &[], &[], &Shape::Number, &mut HostLog::default())
        };
        r.set_clock_ms(ms).unwrap();
        let expected = if first == "now" { 0. } else { ms as f64 };
        assert_eq!(
            read(&mut r, first),
            CallOutcome::Settled(Ok(Value::Number(expected)))
        );
        let snapshot = r.snapshot().unwrap();
        for realm in [&mut r, &mut Realm::fork(&snapshot).unwrap()] {
            realm.set_clock_ms(ms + 50).unwrap();
            assert_eq!(
                read(realm, "now"),
                CallOutcome::Settled(Ok(Value::Number(50.)))
            );
            assert_eq!(
                read(realm, "origin"),
                CallOutcome::Settled(Ok(Value::Number(ms as f64)))
            );
        }
    }
}
#[test]
fn seeded_random_view_uses_the_session_stream_and_only_its_byte_window() {
    let src="export function f(){let a=new Uint8Array(8);let v=new Uint8Array(a.buffer,2,4);if(crypto.getRandomValues(v)!==v)throw 'identity';return Array.from(a).join(',')}";
    let mut r = installed(src, BuiltinUnit::Crypto, 5);
    let call = |r: &mut Realm| r.start_call("f", &[], &[], &Shape::String, &mut HostLog::default());
    let first = call(&mut r);
    let snapshot = r.snapshot().unwrap();
    let CallOutcome::Settled(Ok(v)) = &first else {
        panic!("{first:?}")
    };
    assert!(
        v.text().starts_with("0,0,") && v.text().ends_with(",0,0"),
        "{v:?}"
    );
    let second = call(&mut r);
    assert_ne!(first, second);
    assert_eq!(second, call(&mut Realm::fork(&snapshot).unwrap()));
    assert_ne!(first, call(&mut installed(src, BuiltinUnit::Crypto, 6)));
}
#[test]
fn seeded_interval_rearms_and_can_cancel_itself() {
    let src="export function f(){return new Promise(done=>{let n=0;let id=setInterval(v=>{if(++n===2){clearInterval(id);done(v)}},12,42)})}";
    let mut r = installed(src, BuiltinUnit::Intervals, 0);
    let mut log = HostLog::default();
    let CallOutcome::Pending(call) = r.start_call("f", &[], &[], &Shape::Number, &mut log) else {
        panic!("missing interval")
    };
    for i in 0..2 {
        assert_eq!(log.0.len(), i + 1);
        assert_eq!(log.0[i].1, platform::Operation::TimerSchedule as u32);
        assert_eq!(log.0[i].2[1], HostArg::Number(12.));
        let out = r.deliver(
            r.generation(),
            log.0[i].0,
            Completion::Ok(HostValue::Bool(true)),
            &mut log,
        );
        if i == 1 {
            assert_eq!(out.settled, [(call, Ok(Value::Number(42.)))]);
        }
    }
    assert_eq!(log.0.len(), 2);
}

#[test]
fn seeded_random_uuid_uses_the_session_stream_and_version_four_layout() {
    let src = "export function f(){return crypto.randomUUID()}";
    let mut r = installed(src, BuiltinUnit::Crypto, 17);
    let snapshot = r.snapshot().unwrap();
    let draw = |realm: &mut Realm| {
        let result = realm.start_call("f", &[], &[], &Shape::String, &mut HostLog::default());
        let CallOutcome::Settled(Ok(v)) = result else {
            panic!("{result:?}")
        };
        v.text().to_owned()
    };
    let first = draw(&mut r);
    assert_eq!(first.len(), 36);
    for (i, c) in first.bytes().enumerate() {
        match i {
            8 | 13 | 18 | 23 => assert_eq!(c, b'-'),
            14 => assert_eq!(c, b'4'),
            19 => assert!(matches!(c, b'8' | b'9' | b'a' | b'b')),
            _ => assert!(c.is_ascii_digit() || (b'a'..=b'f').contains(&c)),
        }
    }
    assert_eq!(first, draw(&mut Realm::fork(&snapshot).unwrap()));
    assert_ne!(first, draw(&mut r));
}
