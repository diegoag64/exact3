use exact_js_compile::compile_artifact;
use exact_js_syntax::{parse, Mode, Options};
use exact_js_vm::{verify_with_units, Realm};
use exact_js_vm_api::BuiltinUnit::{Core, Intl};
use exact_js_vm_api::{CallOutcome, Failure, JsRealm, Limits, SessionInputs, Shape, Value};

#[test]
fn intl_bytecode_requires_the_selected_unit() {
    let module = parse(
        "export function main() { return Intl.getCanonicalLocales('EN'); }",
        Mode::Module,
        &Options::default(),
    )
    .unwrap();
    let artifact = compile_artifact(&module).unwrap();
    assert_eq!(artifact.required_units, (Core as u32) | (Intl as u32));
    assert!(verify_with_units(&artifact.encode(), artifact.required_units).is_ok());
    let refused = verify_with_units(&artifact.encode(), Core as u32)
        .err()
        .unwrap();
    assert_eq!(refused.code, "MissingBuiltin");
    assert!(refused.message.contains("Intl"));

    let authored_text = parse(
        "export function main() { return 'Intl.DateTimeFormat.prototype.format'; }",
        Mode::Module,
        &Options::default(),
    )
    .unwrap();
    assert_eq!(
        compile_artifact(&authored_text).unwrap().required_units,
        Core as u32
    );
}
use exact_js_conformance::LocalHost;
use exact_js_intl::{EN, EN_AND_GB};

fn realm(source: &str, inputs: SessionInputs, locales: bool) -> Realm {
    with_locale_data(source, inputs, locales, &EN)
}

fn with_locale_data(
    source: &str,
    inputs: SessionInputs,
    locales: bool,
    data: &'static dyn exact_js_vm::IntlProvider,
) -> Realm {
    let module = parse(
        source,
        Mode::Module,
        &Options {
            declared_locales: locales,
            ..Options::default()
        },
    )
    .unwrap();
    let artifact = compile_artifact(&module).unwrap();
    let verified = verify_with_units(&artifact.encode(), artifact.required_units).unwrap();
    let mut realm = Realm::new(Limits::default(), inputs);
    if artifact.required_units & Intl as u32 != 0 {
        assert!(
            matches!(&realm.load(verified.clone()), Err(Failure::Refused(e))
            if e.code == "builtin.unlinked" && e.message == "Intl")
        );
        realm = realm.with_intl(data);
    }
    realm.load(verified).unwrap();
    realm
}

#[test]
fn intl_reads_only_recorded_session_defaults() {
    let src = r#"let cached;
        export function init() {
            cached = new Intl.DateTimeFormat(undefined, {hour:'numeric',minute:'numeric',timeZoneName:'longOffset'});
            return String(cached.format === cached.format);
        }
        export function check() {
            const current = new Intl.DateTimeFormat(undefined, {hour:'numeric',minute:'numeric',timeZoneName:'longOffset'});
            return JSON.stringify([cached.resolvedOptions().locale,cached.format(),current.resolvedOptions().locale,current.format()]);
        }"#;
    let recorded = SessionInputs {
        clock_ms: 1710054000000,
        locale: "en-GB".into(),
        time_zone: "America/New_York".into(),
        ..SessionInputs::default()
    };
    let mut realm = with_locale_data(src, recorded, true, &EN_AND_GB);
    assert_eq!(call(&mut realm, "init", &[], &[]), "true");
    let image = Realm::encode_snapshot(&realm.snapshot().unwrap());
    let no_data = Realm::new(Limits::default(), SessionInputs::default());
    let changed_data = no_data.with_intl(&EN);
    let refusal = changed_data
        .restore_in_session(&image, Limits::default(), None)
        .err()
        .unwrap();
    assert!(
        refusal.message.contains("Intl data identity"),
        "{refusal:?}"
    );
    let mut restored = realm
        .restore_in_session(&image, Limits::default(), None)
        .unwrap();
    let result = r#"["en-GB","03:00 GMT-04:00","en-GB","03:00 GMT-04:00"]"#;
    assert_eq!(call(&mut realm, "check", &[], &[]), result);
    assert_eq!(call(&mut restored, "check", &[], &[]), result);
}

#[test]
fn intl_prototype_selection_uses_the_locale_declaration() {
    let src = r#"export function main() {
        return JSON.stringify([(1234.5).toLocaleString('en'), 'é'.localeCompare('e', 'en', {sensitivity:'base'})]);
    }"#;
    for (selected, expected) in [(true, r#"["1,234.5",0]"#), (false, r#"["1234.5",1]"#)] {
        let mut realm = realm(src, SessionInputs::default(), selected);
        assert_eq!(call(&mut realm, "main", &[], &[]), expected);
    }
}

#[test]
fn intl_formatter_and_iterator_images_round_trip() {
    let mut realm = realm(
        r#"let nf, pf, lf, rf, coll, segments, iterator;
           export function start() {
             nf = new Intl.NumberFormat('en', {style:'currency',currency:'USD'}).format;
             pf = new Intl.PluralRules('en', {type:'ordinal'});
             lf = new Intl.ListFormat('en', {type:'disjunction'});
             rf = new Intl.RelativeTimeFormat('en', {numeric:'auto'});
             coll = new Intl.Collator('en', {numeric:true}).compare;
             segments = new Intl.Segmenter('en').segment('a🦀b');
             iterator = segments[Symbol.iterator]();
             return iterator.next().value.segment;
           }
           export function refuse() {
             try { new Intl.DateTimeFormat('en', {timeZone:'Invalid/Zone'}); }
             catch (e) { return e.message; }
             return 'missing refusal';
           }
           export function settle() {
             return JSON.stringify([nf(12.34),pf.select(22),lf.format(['a','b']),rf.format(-1,'day'),
               coll('a2','a10'), segments.containing(2).index, iterator.next().value.segment, iterator.next().value.segment]);
           }"#,
        SessionInputs::default(),
        true,
    );
    assert_eq!(call(&mut realm, "start", &[], &[]), "a");
    assert_eq!(
        call(&mut realm, "refuse", &[], &[]),
        "Intl timeZone outside the build's slice"
    );
    let image = Realm::encode_snapshot(&realm.snapshot().unwrap());
    let mut restored = realm
        .restore_in_session(&image, Limits::default(), None)
        .unwrap();
    assert_eq!(
        Realm::encode_snapshot(&restored.snapshot().unwrap()).bytes,
        image.bytes
    );
    let answer = r#"["$12.34","two","a or b","yesterday",-1,1,"🦀","b"]"#;
    assert_eq!(call(&mut realm, "settle", &[], &[]), answer);
    assert_eq!(call(&mut restored, "settle", &[], &[]), answer);
    assert_eq!(
        Realm::encode_snapshot(&realm.snapshot().unwrap()).digest,
        Realm::encode_snapshot(&restored.snapshot().unwrap()).digest
    );
}

#[test]
fn an_aborted_intl_turn_can_resume_from_the_previous_image() {
    use exact_js_vm_api::LimitKind;
    let mut live = realm(
        r#"let iterator;
           export function start(){
              iterator = new Intl.Segmenter('en').segment('ab')[Symbol.iterator]();
              return iterator.next().value.segment;
           }
           export function next(){ return iterator.next().value.segment; }
           export function abort(){
              iterator.next();
              while (true) {}
           }"#,
        SessionInputs::default(),
        true,
    );
    assert_eq!(call(&mut live, "start", &[], &[]), "a");
    let prior = Realm::encode_snapshot(&live.snapshot().unwrap());
    let limits = Limits {
        call_fuel: 20_000,
        ..Limits::default()
    };
    let mut interrupted = live
        .restore_in_session(&prior, limits, Some(SessionInputs::default()))
        .unwrap();
    assert!(matches!(
        interrupted.start_call("abort", &[], &[], &Shape::Unit, &mut LocalHost),
        CallOutcome::Settled(Err(Failure::Limit(LimitKind::Fuel)))
    ));
    assert!(interrupted.snapshot().is_err());
    let mut resumed = live
        .restore_in_session(&prior, Limits::default(), None)
        .unwrap();
    assert_eq!(call(&mut live, "next", &[], &[]), "b");
    assert_eq!(call(&mut resumed, "next", &[], &[]), "b");
}

#[test]
#[cfg(debug_assertions)]
#[ignore = "Counts every selected Intl workload at two sizes"]
fn seeded_intl_work_law() {
    use std::time::Instant;
    let workloads = [
        ("Locale", "Intl.getCanonicalLocales(Array(n).fill('EN-u-kn-true')).join() === 'en-u-kn'", 160),
        ("DateTimeFormat", "(() => { const f = new Intl.DateTimeFormat(undefined,{hour:'numeric',timeZoneName:'longOffset'}); for(let i=0;i<n;i++) if (!f.format(i).includes('GMT')) return false; return true; })()", 200),
        ("NumberFormat", "new Intl.NumberFormat().format('0.'+'1'.repeat(n)) === '0.111'", 24),
        ("PluralRules", "(() => { const f = new Intl.PluralRules(); for(let i=0;i<n;i++) if (f.select(1) !== 'one') return false; return true; })()", 64),
        ("Collator", "new Intl.Collator().compare('é'.repeat(n),'e\u{301}'.repeat(n)) === 0", 120),
        ("ListFormat", "new Intl.ListFormat().format(Array(n).fill('x')).endsWith('and x')", 24),
        ("RelativeTimeFormat", "(() => { const f = new Intl.RelativeTimeFormat(); for(let i=0;i<n;i++) if (f.format(2,'day') !== 'in 2 days') return false; return true; })()", 100),
        ("Segmenter", "new Intl.Segmenter().segment('xy'.repeat(n)).containing(n).segment === 'x'", 24),
    ];
    for (id, expression, slope) in workloads {
        for n in [32, 256] {
            for (locale, data) in [("en", &EN), ("en-GB", &EN_AND_GB)] {
                let src = format!(
                    "export function check(n){{return String(({expression}));}}
                     export function seed(n){{let result; for(let i=0;i<32;i++) result=({expression});return String(result);}}"
                );
                let inputs = SessionInputs {
                    locale: locale.into(),
                    ..SessionInputs::default()
                };
                let mut realm = with_locale_data(&src, inputs, true, data);
                let args = [Value::Number(f64::from(n))];
                let time = Instant::now();
                let first = realm.intl_work();
                assert_eq!(
                    call(&mut realm, "check", &args, &[Shape::Number]),
                    "true",
                    "{id}"
                );
                let actual = realm.intl_work() - first;
                let maximum = 512 + n as usize * slope;
                println!(
                    "{id}\t{locale}\t{n}\t{actual}\t{maximum}\t{} ns",
                    time.elapsed().as_nanos()
                );
                assert!(
                    (n as usize..=maximum).contains(&actual),
                    "{id}: {actual} at n={n}, bound {maximum}"
                );
                if n == 32 {
                    let first = realm.intl_work();
                    assert_eq!(
                        call(&mut realm, "seed", &args, &[Shape::Number]),
                        "true",
                        "{id}"
                    );
                    let seeded = realm.intl_work() - first;
                    assert!(seeded > maximum, "{id}: repeated work {seeded} at n={n}");
                    println!("{id}\t{locale}\tseed\t{seeded}");
                }
            }
        }
    }
}

fn call(realm: &mut Realm, name: &str, args: &[Value], shapes: &[Shape]) -> String {
    match realm.start_call(name, args, shapes, &Shape::String, &mut LocalHost) {
        CallOutcome::Settled(Ok(value)) => value.as_str().unwrap().to_owned(),
        actual => panic!("{name}: {actual:?}"),
    }
}

#[test]
fn intl_locale_state_survives_image_and_fork() {
    let mut live = realm(
        r#"let kept;
           export function init() {
             kept = new Intl.Locale('EN-latn-us-u-kn-true', {calendar:'gregory'});
             return typeof Intl;
           }
           export function read() {
             return JSON.stringify([kept.toString(), kept.baseName, kept.numeric, kept.calendar,
               Intl.getCanonicalLocales(['IW-il', kept, 'he-IL', 'sr-latn-rs'])]);
           }"#,
        SessionInputs::default(),
        true,
    );
    assert_eq!(call(&mut live, "init", &[], &[]), "object");
    let snapshot = live.snapshot().unwrap();
    let image = Realm::encode_snapshot(&snapshot);
    let mut fork = Realm::fork(&snapshot).unwrap();
    let mut restore = live
        .restore_in_session(&image, Limits::default(), None)
        .unwrap();
    assert_eq!(
        image.digest,
        Realm::encode_snapshot(&restore.snapshot().unwrap()).digest
    );
    let expected = r#"["en-Latn-US-u-ca-gregory-kn","en-Latn-US",true,"gregory",["he-IL","en-Latn-US-u-ca-gregory-kn","sr-Latn-RS"]]"#;
    for realm in [&mut live, &mut fork, &mut restore] {
        assert_eq!(call(realm, "read", &[], &[]), expected);
    }
    assert_eq!(live.fuel_spent(), restore.fuel_spent());
}

#[test]
fn seeded_intl_locale_rejects_invalid_subtags_and_receivers() {
    let mut realm = realm(
        r#"export function main(tag) {
             try { return Intl.getCanonicalLocales([tag]).join(); }
             catch (e) { return e.name + ": " + e.message; }
           }
           export function unbranded() {
             try { return Intl.Locale.prototype.toString.call(Object.create(Intl.Locale.prototype)); }
             catch (e) { return e.name; }
           }"#,
        SessionInputs::default(),
        true,
    );
    let run =
        |realm: &mut Realm, tag: &str| call(realm, "main", &[Value::str(tag)], &[Shape::String]);
    assert_eq!(run(&mut realm, "en-Latn"), "en-Latn");
    assert_eq!(
        run(&mut realm, "en--Latn"),
        "RangeError: Intl locale identifier"
    );
    assert_eq!(call(&mut realm, "unbranded", &[], &[]), "TypeError");
}

#[test]
fn the_session_zone_arrives_with_its_rules_and_never_makes_a_constructor_throw() {
    let src = r#"let kept;
        export function init() {
            kept = new Intl.DateTimeFormat('en', {hour:'numeric',minute:'numeric',timeZoneName:'longOffset',hourCycle:'h23'});
            return kept.resolvedOptions().timeZone + ' ' + kept.format(1710054000000);
        }
        export function again() { return kept.format(1710054000000); }"#;
    let module = parse(
        src,
        Mode::Module,
        &Options {
            declared_locales: true,
            ..Options::default()
        },
    )
    .unwrap();
    let artifact = compile_artifact(&module).unwrap();
    let program = verify_with_units(&artifact.encode(), artifact.required_units).unwrap();
    let session = |zone: &str, rules: Vec<u8>| SessionInputs {
        time_zone: zone.into(),
        time_zone_rules: rules,
        ..SessionInputs::default()
    };
    // A zone outside the slice without rules is refused when the realm is created, by name.
    let mut bare = Realm::new(Limits::default(), session("America/Detroit", vec![])).with_intl(&EN);
    let refusal = bare.load(program.clone()).err().unwrap();
    assert!(
        matches!(&refusal, Failure::Refused(r) if r.code == "intl.session" && r.message.contains("America/Detroit")),
        "{refusal:?}"
    );
    // Malformed rules are refused the same way.
    let mut malformed =
        Realm::new(Limits::default(), session("America/Detroit", vec![1, 0, 7])).with_intl(&EN);
    assert!(
        matches!(malformed.load(program.clone()), Err(Failure::Refused(r)) if r.code == "intl.session")
    );
    // With the host's rules the zone formats; Detroit keeps New York's rules.
    let rules = exact_js_intl::zone_rules("America/New_York").unwrap();
    let mut live = Realm::new(Limits::default(), session("America/Detroit", rules)).with_intl(&EN);
    live.load(program).unwrap();
    assert_eq!(
        call(&mut live, "init", &[], &[]),
        "America/Detroit 03:00 GMT-04:00"
    );
    // The formatter keeps the rules: restored into a UTC session, it formats as before.
    let image = Realm::encode_snapshot(&live.snapshot().unwrap());
    let mut restored = live
        .restore_in_session(&image, Limits::default(), Some(SessionInputs::default()))
        .unwrap();
    assert_eq!(call(&mut restored, "again", &[], &[]), "03:00 GMT-04:00");
    assert_eq!(call(&mut live, "again", &[], &[]), "03:00 GMT-04:00");
    // A restore into a session whose zone has no rules and is outside the slice is refused.
    let refused = live
        .restore_in_session(
            &image,
            Limits::default(),
            Some(session("Asia/Thimphu", vec![])),
        )
        .err()
        .unwrap();
    assert_eq!(refused.code, "intl.session");
}

/// The VM's interval: the most work any step may do between two fuel checks.
#[cfg(debug_assertions)]
const INTERVAL: usize = 4096;

#[test]
#[cfg(debug_assertions)]
#[ignore = "Counts the unit's loop steps between fuel charges over adversarial inputs"]
fn intl_work_between_charges_stays_under_the_interval_and_grows_linearly() {
    let workloads = [
        ("Collator combining run", "new Intl.Collator().compare('a'+'\\u0301\\u0323'.repeat(n),'a'+'\\u0323\\u0301'.repeat(n))"),
        ("Collator digit run", "new Intl.Collator('en',{numeric:true}).compare('0'.repeat(n)+'1','0'.repeat(n)+'2')"),
        ("Collator long text", "new Intl.Collator().compare('ab'.repeat(n),'ab'.repeat(n)+'c')"),
        ("Segmenter", "new Intl.Segmenter().segment('x\\u0301'.repeat(n)).containing(1).segment"),
        ("ListFormat", "new Intl.ListFormat().format(Array(n).fill('x')).length"),
        ("ListFormat long element", "new Intl.ListFormat().format(['x'.repeat(n*8),'y']).length"),
        ("Locale long tag", "Intl.getCanonicalLocales('en-'+Array.from({length:n},(_, i)=>'v'+String(i).padStart(6,'0')).join('-'))[0].length"),
        ("Locale list", "Intl.getCanonicalLocales(Array(n).fill('EN-us')).length"),
        ("NumberFormat digit run", "new Intl.NumberFormat().format('1'.repeat(n)).length"),
        ("NumberFormat fraction run", "new Intl.NumberFormat('en',{maximumFractionDigits:100}).format('0.'+'7'.repeat(n)).length"),
        ("NumberFormat exact integer", "new Intl.NumberFormat().format(10n**BigInt(n)).length"),
        ("PluralRules", "new Intl.PluralRules().select(Number('1'.repeat(Math.min(n,300))))"),
    ];
    let mut findings = Vec::new();
    for (name, expression) in workloads {
        let mut work = Vec::new();
        for n in [512usize, 4096] {
            let src = format!("export function run(n){{return String(({expression}));}}");
            let module = parse(&src, Mode::Module, &Options::default()).unwrap();
            let artifact = compile_artifact(&module).unwrap();
            let program = verify_with_units(&artifact.encode(), artifact.required_units).unwrap();
            let limits = Limits {
                call_fuel: 1 << 40,
                task_fuel: 1 << 40,
                ..Limits::default()
            };
            let mut realm = Realm::with_builtins(
                limits,
                SessionInputs::default(),
                &exact_js_bigint::BigIntTypedArrays,
            )
            .with_bigint_provider(&exact_js_bigint::BigInts)
            .with_intl(&EN);
            realm.load(program).unwrap();
            realm.take_intl_widest();
            let first = realm.intl_work();
            let args = [Value::Number(n as f64)];
            match realm.start_call(
                "run",
                &args,
                &[Shape::Number],
                &Shape::String,
                &mut LocalHost,
            ) {
                CallOutcome::Settled(Ok(_)) => {}
                other => findings.push(format!("{name} n={n}: {other:?}")),
            }
            let widest = realm.take_intl_widest();
            let spent = realm.intl_work() - first;
            println!("{name}\t{n}\twork {spent}\twidest {widest}");
            if widest >= INTERVAL {
                findings.push(format!("{name} n={n}: {widest} steps between charges"));
            }
            work.push(spent);
        }
        // Linear: eight times the input costs at most ten times the work.
        if work[1] > work[0] * 10 {
            findings.push(format!("{name}: work {} then {}", work[0], work[1]));
        }
    }
    assert!(findings.is_empty(), "{}", findings.join("\n"));
}

#[test]
fn zone_identities_stay_primary_where_transitions_are_shared() {
    let src = r#"export function main() {
        const zone = z => new Intl.DateTimeFormat('en', {timeZone: z}).resolvedOptions().timeZone;
        const listed = Intl.supportedValuesOf('timeZone');
        return JSON.stringify([
            ['Europe/Copenhagen', 'America/Nassau', 'Asia/Calcutta', 'US/Eastern', 'GMT', 'Etc/GMT',
             'Etc/UTC', 'Europe/Kiev', 'europe/berlin'].map(zone),
            ['Europe/Copenhagen', 'America/Nassau', 'UTC', 'Asia/Kolkata'].map(z => listed.includes(z)),
            ['Asia/Calcutta', 'US/Eastern', 'Etc/UTC'].map(z => listed.includes(z)),
        ]);
    }"#;
    let mut realm = realm(src, SessionInputs::default(), true);
    assert_eq!(
        call(&mut realm, "main", &[], &[]),
        r#"[["Europe/Copenhagen","America/Nassau","Asia/Kolkata","America/New_York","UTC","UTC","UTC","Europe/Kyiv","Europe/Berlin"],[true,true,true,true],[false,false,false]]"#
    );
}

/// Coerced arguments stay rooted across the reservations that can collect; run with
/// `EXACT_JS_GC_STRESS=1` in a development build, every reservation collects.
#[test]
fn coerced_strings_survive_a_collection_at_every_reservation() {
    let src = r#"export function main() {
        const text = s => ({ toString() { return s; } });
        return JSON.stringify([
            new Intl.Collator().compare(12, 13),
            'a'.localeCompare(text('b'), text('en')),
            new Intl.NumberFormat(text('en'), {style: text('currency'), currency: text('usd')}).format(text('1.5')),
            new Intl.Locale(text('en-gb'), {region: text('US')}).toString(),
            new Intl.DateTimeFormat('en', {timeZone: text('Asia/Tokyo'), hour: 'numeric', hourCycle: 'h23'}).format(0),
            new Intl.RelativeTimeFormat('en').format(text('2'), text('days')),
            Intl.getCanonicalLocales([text('EN-us'), text('en-GB')]),
        ]);
    }"#;
    let mut realm = realm(src, SessionInputs::default(), true);
    assert_eq!(
        call(&mut realm, "main", &[], &[]),
        r#"[-1,-1,"$1.50","en-US","09","in 2 days",["en-US","en-GB"]]"#
    );
}
