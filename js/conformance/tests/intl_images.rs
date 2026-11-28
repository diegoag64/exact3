//! Images that are wrong: every private slot of every class of the internationalisation unit is
//! written missing, with another type, out of range, or as another class's state. Restore
//! refuses by name or yields an object whose operations settle; nothing panics.
use exact_js_compile::compile_artifact;
use exact_js_conformance::LocalHost;
use exact_js_intl::{EN, EN_AND_GB};
use exact_js_syntax::{parse, Mode, Options};
use exact_js_vm::{
    verify_with_units, BuiltinResult, IntlClass, IntlContext, IntlMember, IntlPrimitive,
    IntlProvider, IntlState, JsValue as V, Realm,
};
use exact_js_vm_api::{CallOutcome, JsRealm, Limits, SessionInputs, Shape, Value};

/// One state slot of a class and its replacements.
struct Slot {
    class: u16,
    path: &'static [&'static str],
}

#[derive(Clone, Copy, Debug)]
enum Mutation {
    Missing,
    OtherType,
    OutOfRange,
    OtherClass,
}

const SLOTS: &[(u16, &[&str])] = &[
    (80, &["locale"]),
    (80, &["numberingSystem"]),
    (80, &["style"]),
    (80, &["currency"]),
    (80, &["currencyDisplay"]),
    (80, &["currencySign"]),
    (80, &["minimumIntegerDigits"]),
    (80, &["minimumFractionDigits"]),
    (80, &["maximumFractionDigits"]),
    (80, &["useGrouping"]),
    (80, &["notation"]),
    (80, &["signDisplay"]),
    (80, &["roundingIncrement"]),
    (80, &["roundingMode"]),
    (80, &["roundingPriority"]),
    (80, &["trailingZeroDisplay"]),
    (64, &["pattern"]),
    (64, &["options"]),
    (64, &["options", "locale"]),
    (64, &["options", "timeZone"]),
    (64, &["options", "calendar"]),
    (128, &["locale"]),
    (128, &["type"]),
    (128, &["minimumFractionDigits"]),
    (128, &["maximumFractionDigits"]),
    (128, &["roundingMode"]),
    (144, &["locale"]),
    (144, &["usage"]),
    (144, &["sensitivity"]),
    (144, &["ignorePunctuation"]),
    (144, &["numeric"]),
    (144, &["caseFirst"]),
    (112, &["locale"]),
    (112, &["type"]),
    (112, &["style"]),
    (96, &["locale"]),
    (96, &["style"]),
    (96, &["numeric"]),
    (160, &["locale"]),
    (160, &["granularity"]),
    (176, &["input"]),
    (176, &["offsets"]),
    (16, &[]),
];

fn slots() -> Vec<(Slot, Mutation)> {
    let mut cases = Vec::new();
    for &(class, path) in SLOTS {
        for mutation in [
            Mutation::Missing,
            Mutation::OtherType,
            Mutation::OutOfRange,
            Mutation::OtherClass,
        ] {
            cases.push((Slot { class, path }, mutation));
        }
    }
    cases
}

/// Delegates to the English provider and, for the selected case, replaces a new instance's
/// state with a mutated copy before the image is written.
struct Mutating {
    case: usize,
}

fn keys(
    cx: &mut IntlContext<'_>,
    record: V,
    names: &[&'static str],
) -> BuiltinResult<Vec<(&'static [u8], V)>> {
    let mut fields = Vec::new();
    for name in names {
        let value = cx.get(record, name.as_bytes())?;
        if value != V::UNDEFINED {
            fields.push((name.as_bytes(), value));
        }
    }
    Ok(fields)
}

const NAMES: &[&str] = &[
    "locale",
    "numberingSystem",
    "style",
    "currency",
    "currencyDisplay",
    "currencySign",
    "unit",
    "unitDisplay",
    "minimumIntegerDigits",
    "minimumFractionDigits",
    "maximumFractionDigits",
    "minimumSignificantDigits",
    "maximumSignificantDigits",
    "useGrouping",
    "notation",
    "compactDisplay",
    "signDisplay",
    "roundingIncrement",
    "roundingMode",
    "roundingPriority",
    "trailingZeroDisplay",
    "type",
    "usage",
    "sensitivity",
    "ignorePunctuation",
    "collation",
    "numeric",
    "caseFirst",
    "granularity",
    "pattern",
    "options",
    "calendar",
    "timeZone",
    "hourCycle",
    "hour12",
    "input",
    "offsets",
    "year",
    "month",
    "day",
];

fn mutate(
    cx: &mut IntlContext<'_>,
    record: V,
    path: &[&str],
    mutation: Mutation,
    other: V,
) -> BuiltinResult<V> {
    let Some((&first, rest)) = path.split_first() else {
        return Ok(match mutation {
            Mutation::Missing | Mutation::OtherType => V::int(7),
            Mutation::OutOfRange => cx.text("en--US")?,
            Mutation::OtherClass => other,
        });
    };
    let mut fields = keys(cx, record, NAMES)?;
    let at = fields.iter().position(|(k, _)| *k == first.as_bytes());
    let replacement = match (mutation, rest.is_empty()) {
        (Mutation::Missing, true) => None,
        (Mutation::OtherType, true) => Some(match fields.get(at.unwrap_or(0)).map(|f| f.1) {
            Some(v) if v.as_number().is_some() => cx.text("x")?,
            _ => V::int(7),
        }),
        (Mutation::OutOfRange, true) => Some(match fields.get(at.unwrap_or(0)).map(|f| f.1) {
            Some(v) if v.as_number().is_some() => V::number(1e9),
            _ => cx.text("nonsense")?,
        }),
        (Mutation::OtherClass, true) => Some(other),
        (_, false) => {
            let inner = cx.get(record, first.as_bytes())?;
            Some(mutate(cx, inner, rest, mutation, other)?)
        }
    };
    match (at, replacement) {
        (Some(i), None) => {
            fields.remove(i);
        }
        (Some(i), Some(v)) => fields[i].1 = v,
        (None, Some(v)) => fields.push((first.as_bytes(), v)),
        (None, None) => {}
    }
    cx.data(&fields)
}

impl IntlProvider for Mutating {
    fn data_id(&self) -> [u8; 32] {
        EN.data_id()
    }
    fn functions(&self) -> &'static [IntlMember] {
        EN.functions()
    }
    fn classes(&self) -> &'static [IntlClass] {
        EN.classes()
    }
    fn call(
        &self,
        cx: &mut IntlContext<'_>,
        id: u16,
        receiver: V,
        args: &[V],
        construct: bool,
    ) -> BuiltinResult<V> {
        let object = EN.call(cx, id, receiver, args, construct)?;
        let Some((slot, mutation)) = slots().into_iter().nth(self.case) else {
            return Ok(object);
        };
        // Segments are made by `segment`, every other instance by its constructor.
        let class = if id == 163 { 176 } else { id };
        if class != slot.class || !object.is_object() {
            return Ok(object);
        }
        let state = cx.state(object, class)?;
        let other_class = if class == 144 { 112 } else { 144 };
        let other = cx.text("unrelated")?;
        let other = cx.data(&[
            (b"locale", other),
            (b"class", V::int(i32::from(other_class))),
        ])?;
        let mutated = if class == 16 {
            match mutation {
                Mutation::Missing | Mutation::OtherType => V::int(7),
                Mutation::OutOfRange => cx.text("en--US")?,
                Mutation::OtherClass => other,
            }
        } else {
            mutate(cx, state, slot.path, mutation, other)?
        };
        cx.instance(class, mutated)
    }
    fn primitive(
        &self,
        cx: &mut IntlContext<'_>,
        operation: IntlPrimitive,
        receiver: V,
        args: &[V],
    ) -> BuiltinResult<V> {
        EN.primitive(cx, operation, receiver, args)
    }
    fn admit(&self, inputs: &SessionInputs) -> Result<(), String> {
        EN.admit(inputs)
    }
    fn validate(&self, state: &mut dyn IntlState, class: u16, value: V) -> Result<(), String> {
        EN.validate(state, class, value)
    }
}

const PROGRAM: &str = r#"let kept;
export function make(kind) {
  if (kind === 0) kept = new Intl.NumberFormat('en', {style: 'currency', currency: 'USD'});
  if (kind === 1) kept = new Intl.DateTimeFormat('en', {hour: 'numeric', timeZone: 'America/New_York'});
  if (kind === 2) kept = new Intl.PluralRules('en');
  if (kind === 3) kept = new Intl.Collator('en');
  if (kind === 4) kept = new Intl.ListFormat('en');
  if (kind === 5) kept = new Intl.RelativeTimeFormat('en');
  if (kind === 6) kept = new Intl.Segmenter('en');
  if (kind === 7) kept = new Intl.Segmenter('en').segment('ab');
  if (kind === 8) kept = new Intl.Locale('en-GB');
  return typeof kept;
}
export function use() {
  const out = [];
  const each = [
    o => o.format(1234.5), o => o.formatToParts(-1), o => o.resolvedOptions(), o => o.select(1),
    o => o.selectRange(1, 2), o => o.compare('a', 'b'), o => o.format(['a', 'b']),
    o => o.format(1, 'day'), o => o.formatToParts(0), o => Array.from(o.segment('áb')),
    o => o.containing(1), o => Array.from(o), o => o.toString(), o => o.baseName, o => o.maximize().toString(),
  ];
  for (const f of each) {
    try { out.push(JSON.stringify(f(kept))); } catch (e) { out.push(e.name); }
  }
  return out.join('|');
}"#;

fn realm(provider: &'static dyn IntlProvider) -> Realm {
    let module = parse(
        PROGRAM,
        Mode::Module,
        &Options {
            declared_locales: true,
            ..Options::default()
        },
    )
    .unwrap();
    let artifact = compile_artifact(&module).unwrap();
    let program = verify_with_units(&artifact.encode(), artifact.required_units).unwrap();
    let mut realm = Realm::new(Limits::default(), SessionInputs::default()).with_intl(provider);
    realm.load(program).unwrap();
    realm
}

fn call(realm: &mut Realm, name: &str, args: &[Value]) -> Result<String, String> {
    let shapes = vec![Shape::Number; args.len()];
    match realm.start_call(name, args, &shapes, &Shape::String, &mut LocalHost) {
        CallOutcome::Settled(Ok(value)) => Ok(value.as_str().unwrap().to_owned()),
        other => Err(format!("{other:?}")),
    }
}

fn kind_of(class: u16) -> f64 {
    match class {
        80 => 0.,
        64 => 1.,
        128 => 2.,
        144 => 3.,
        112 => 4.,
        96 => 5.,
        160 => 6.,
        176 => 7.,
        _ => 8.,
    }
}

/// The seed: a host provider that accepts every state, as restore did before validation.
struct Accepting;

impl IntlProvider for Accepting {
    fn data_id(&self) -> [u8; 32] {
        EN.data_id()
    }
    fn functions(&self) -> &'static [IntlMember] {
        EN.functions()
    }
    fn classes(&self) -> &'static [IntlClass] {
        EN.classes()
    }
    fn call(
        &self,
        cx: &mut IntlContext<'_>,
        id: u16,
        receiver: V,
        args: &[V],
        construct: bool,
    ) -> BuiltinResult<V> {
        EN.call(cx, id, receiver, args, construct)
    }
    fn primitive(
        &self,
        cx: &mut IntlContext<'_>,
        operation: IntlPrimitive,
        receiver: V,
        args: &[V],
    ) -> BuiltinResult<V> {
        EN.primitive(cx, operation, receiver, args)
    }
    fn admit(&self, inputs: &SessionInputs) -> Result<(), String> {
        EN.admit(inputs)
    }
    fn validate(&self, _: &mut dyn IntlState, _: u16, _: V) -> Result<(), String> {
        Ok(())
    }
}

static ACCEPTING: Accepting = Accepting;

#[test]
fn every_mutated_class_state_is_refused_at_restore_or_works() {
    let (cases, refused, findings) = run_cases(&EN);
    assert!(refused > cases / 2, "the instrument mutated too little");
    assert!(findings.is_empty(), "{}", findings.join("\n"));
}

#[test]
fn seeded_restore_without_validation_is_refused_by_the_instrument() {
    let (_, refused, findings) = run_cases(&ACCEPTING);
    assert_eq!(refused, 0);
    let panics = findings.iter().filter(|f| f.starts_with("panic")).count();
    println!("seed findings {}\tpanics {panics}", findings.len());
    assert!(findings.len() > 10, "{}", findings.join("\n"));
}

fn run_cases(provider: &'static dyn IntlProvider) -> (usize, usize, Vec<String>) {
    let cases = slots();
    let (mut refused, mut working, mut findings) = (0, 0, Vec::new());
    for (index, (slot, mutation)) in cases.iter().enumerate() {
        // Each case has its own provider, so cases running at once never share a mutation.
        let mutating: &'static Mutating = Box::leak(Box::new(Mutating { case: index }));
        let mut live = realm(mutating);
        let made = call(&mut live, "make", &[Value::Number(kind_of(slot.class))]);
        assert_eq!(
            made.as_deref(),
            Ok("object"),
            "{:?} {mutation:?}",
            slot.path
        );
        let image = Realm::encode_snapshot(&live.snapshot().unwrap());
        let host = Realm::new(Limits::default(), SessionInputs::default()).with_intl(provider);
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            match host.restore_in_session(&image, Limits::default(), None) {
                Err(refusal) => Err(refusal),
                Ok(mut restored) => Ok(call(&mut restored, "use", &[])),
            }
        }));
        match outcome {
            Err(_) => findings.push(format!(
                "panic: class {} {:?} {mutation:?}",
                slot.class, slot.path
            )),
            Ok(Err(refusal)) => {
                assert!(refusal.message.contains("Intl class state"), "{refusal:?}");
                refused += 1;
            }
            Ok(Ok(Ok(answers))) => {
                // An accepted state is a working one: no operation the class has throws a
                // RangeError or TypeError that the unmutated instance does not.
                let mut clean = realm(&EN);
                call(&mut clean, "make", &[Value::Number(kind_of(slot.class))]).unwrap();
                let expected = call(&mut clean, "use", &[]).unwrap();
                let broken = answers
                    .split('|')
                    .zip(expected.split('|'))
                    .any(|(a, e)| matches!(a, "RangeError" | "TypeError") && a != e);
                if broken {
                    findings.push(format!(
                        "accepted but broken: class {} {:?} {mutation:?}\n  {answers}\n  {expected}",
                        slot.class, slot.path
                    ));
                }
                working += 1;
            }
            Ok(Ok(Err(error))) => findings.push(format!(
                "unsettled: class {} {:?} {mutation:?}: {error}",
                slot.class, slot.path
            )),
        }
    }
    println!(
        "cases {}\trefused {refused}\tworking {working}",
        cases.len()
    );
    (cases.len(), refused, findings)
}

#[test]
fn a_changed_provider_identity_refuses_restore_and_a_later_rebinding() {
    let mut live = realm(&EN);
    call(&mut live, "make", &[Value::Number(4.)]).unwrap();
    let image = Realm::encode_snapshot(&live.snapshot().unwrap());
    let other = Realm::new(Limits::default(), SessionInputs::default()).with_intl(&EN_AND_GB);
    let refusal = other
        .restore_in_session(&image, Limits::default(), None)
        .err()
        .unwrap();
    assert!(
        refusal.message.contains("Intl data identity"),
        "{refusal:?}"
    );
    // A loaded realm keeps the provider it loaded with: offering another refuses by name.
    let mut rebound = live.with_intl(&EN_AND_GB);
    let answer = call(&mut rebound, "use", &[]);
    assert!(
        answer.as_ref().is_err_and(|e| e.contains("intl.rebound")),
        "{answer:?}"
    );
    assert!(rebound.snapshot().is_err_and(|r| r.code == "intl.rebound"));
}

#[test]
fn a_realm_with_every_intrinsic_materialised_round_trips() {
    use exact_js_bigint::{BigIntTypedArrays, BigInts};
    let source = r#"let kept;
    export function main() {
      function* g() { yield 1; }
      async function a() {}
      async function* ag() {}
      const typed = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array,
        Uint32Array, Float32Array, Float64Array, BigInt64Array, BigUint64Array].map(T => new T(1));
      const segments = new Intl.Segmenter('en').segment('ab');
      kept = [Object, Function, Array, String, Number, Boolean, Symbol, Date, Math, JSON, Promise, Map,
        Set, WeakMap, WeakSet, Proxy, Reflect, RegExp, Error, TypeError,
        RangeError, SyntaxError, ReferenceError, EvalError, URIError, AggregateError, ArrayBuffer,
        DataView, BigInt, typed, g(), a, ag(), [][Symbol.iterator](), new Map().entries(),
        new Set().values(), ''[Symbol.iterator](), /a/g[Symbol.matchAll]('a'), [].values().map(x => x),
        new Intl.NumberFormat('en'), new Intl.DateTimeFormat('en'), new Intl.PluralRules('en'),
        new Intl.Collator('en'), new Intl.ListFormat('en'), new Intl.RelativeTimeFormat('en'),
        segments, segments[Symbol.iterator](), new Intl.Locale('en'), 1n, new Error('x').stack,
        Iterator, globalThis, g.constructor, a.constructor, ag.constructor, Object.getPrototypeOf(g),
        Object.getPrototypeOf(ag), Promise.resolve(1), new Proxy({}, {}), new DataView(new ArrayBuffer(8)),
        Object.getPrototypeOf(Int8Array), [1].entries(), 'a'.matchAll(/a/g), Iterator.from([1]),
        [].keys().filter(x => x), new WeakMap(), new WeakSet(), Symbol('s'), new Date(0), Math.max];
      return String(kept.length);
    }"#;
    let module = parse(source, Mode::Module, &Options::default()).unwrap();
    let artifact = compile_artifact(&module).unwrap();
    let program = verify_with_units(&artifact.encode(), artifact.required_units).unwrap();
    let fresh = || {
        Realm::with_builtins(
            Limits::default(),
            SessionInputs::default(),
            &BigIntTypedArrays,
        )
        .with_bigint_provider(&BigInts)
        .with_regexp(&exact_js_regexp::REGEXP_WITH_PROPERTIES)
        .with_normalizer(&exact_js_normalize::Unicode18)
        .with_intl(&EN)
    };
    let mut live = fresh();
    live.load(program).unwrap();
    assert_eq!(call(&mut live, "main", &[]).unwrap(), "70");
    let image = Realm::encode_snapshot(&live.snapshot().unwrap());
    let restored = fresh()
        .restore_in_session(&image, Limits::default(), None)
        .unwrap();
    assert_eq!(
        Realm::encode_snapshot(&restored.snapshot().unwrap()).digest,
        image.digest
    );
}

#[test]
fn a_segmenter_over_an_unpaired_surrogate_restores() {
    let src = r#"let kept;
      export function make() { kept = new Intl.Segmenter('en').segment('a\ud800b'); return 'x'; }
      export function read() { return JSON.stringify(Array.from(kept, s => s.index)); }"#;
    let module = parse(src, Mode::Module, &Options::default()).unwrap();
    let artifact = compile_artifact(&module).unwrap();
    let program = verify_with_units(&artifact.encode(), artifact.required_units).unwrap();
    let mut live = Realm::new(Limits::default(), SessionInputs::default()).with_intl(&EN);
    live.load(program).unwrap();
    call(&mut live, "make", &[]).unwrap();
    let image = Realm::encode_snapshot(&live.snapshot().unwrap());
    let mut restored = live
        .restore_in_session(&image, Limits::default(), None)
        .unwrap();
    assert_eq!(call(&mut restored, "read", &[]).unwrap(), "[0,1,2]");
}
