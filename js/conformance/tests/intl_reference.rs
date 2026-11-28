//! The internationalisation unit against a frozen ECMA-402 reference (`intl-reference.json`,
//! recorded once by `intl-reference.mjs` from the engine it names). A call throws exactly when the
//! reference throws, with the same error constructor; inside the slice the answer is compared too.
use exact_js_bigint::{BigIntTypedArrays, BigInts};
use exact_js_compile::compile_artifact;
use exact_js_conformance::LocalHost;
use exact_js_syntax::{parse, Mode, Options};
use exact_js_vm::{verify_with_units, Realm};
use exact_js_vm_api::BuiltinUnit;
use exact_js_vm_api::{CallOutcome, JsRealm, Limits, SessionInputs, Shape};
use std::collections::BTreeMap;

const REFERENCE: &str = include_str!("intl-reference.json");

/// Departures from the reference that the slice declares: a site prefix, a source fragment,
/// and why. Each matches only an engine-only exception or an answer whose data is outside the
/// slice; the awaited record carries the same rows.
const DECLARED: &[(&str, &str, &str, &str)] = &[
    (
        "Segmenter",
        "granularity:'word'",
        "RangeError: Intl Segmenter granularity word",
        "word segmentation tables are outside the slice",
    ),
    (
        "Segmenter",
        "granularity:'sentence'",
        "RangeError: Intl Segmenter granularity sentence",
        "sentence segmentation tables are outside the slice",
    ),
    (
        "DateTimeFormat timeZone",
        "",
        "RangeError: Intl timeZone outside the build's slice",
        "a named zone outside the build's slice, asked for by name",
    ),
];

const DAY_PERIOD: &str =
    "TR35 gives `B` the flexible periods only, so 00:00 is night; the reference answers morning";
const WIDTH: &str = "TR35 keeps a numeric field at its requested width; the reference narrows a lone minute or second";
const PRIORITY: &str = "ECMA-402 reports both digit kinds under a rounding priority, as the reference does for NumberFormat";
const INCREMENT: &str = "with an increment the fraction defaults are made equal, so ECMA-402 accepts it; the reference refuses";
const VARIANTS: &str = "the reference engine predates the Locale `variants` option and getter";
const ZERO: &str = "ToIntlMathematicalValue makes a value that rounds to zero as a Number zero; the reference keeps its digits";
const INFINITE: &str = "ToIntlMathematicalValue makes a value beyond the largest Number infinite; the reference does so for decimal strings only";
const GB9: &str = "the pinned Unicode 18.0.0 joins a conjunct linker to a following consonant (GraphemeBreakTest rule 9.3); the reference engine has Unicode 17";
const UTC: &str = "the primary time zone identifiers include UTC; the reference omits it";

/// Expectations pinned against the reference: the source, this unit's answer, and why.
const PINNED: &[(&str, &str, &str)] = &[
    ("Array.from(new Intl.Segmenter(\"en\").segment(\"्क\"),s=>s.segment)", "[\"्क\"]", GB9),
    ("Array.from(new Intl.Segmenter(\"en\").segment(\"a्क\"),s=>s.segment)", "[\"a्क\"]", GB9),
    ("Array.from(new Intl.Segmenter(\"en-GB\").segment(\"्क\"),s=>s.segment)", "[\"्क\"]", GB9),
    ("Array.from(new Intl.Segmenter(\"en-GB\").segment(\"a्क\"),s=>s.segment)", "[\"a्क\"]", GB9),
    (
        "new Intl.NumberFormat('en').format('0x'+'f'.repeat(400))",
        "\"∞\"",
        INFINITE,
    ),
    ("(f=>[f.format(0),f.formatToParts(0)])(new Intl.DateTimeFormat(\"en\",{dayPeriod:'narrow'}))", "[\"at night\",[{\"type\":\"dayPeriod\",\"value\":\"at night\"}]]", DAY_PERIOD),
    ("(f=>[f.format(0),f.formatToParts(0)])(new Intl.DateTimeFormat(\"en-GB\",{dayPeriod:'narrow'}))", "[\"at night\",[{\"type\":\"dayPeriod\",\"value\":\"at night\"}]]", DAY_PERIOD),
    ("(f=>[f.format(0),f.formatToParts(0)])(new Intl.DateTimeFormat(\"en\",{dayPeriod:'long'}))", "[\"at night\",[{\"type\":\"dayPeriod\",\"value\":\"at night\"}]]", DAY_PERIOD),
    ("(f=>[f.format(0),f.formatToParts(0)])(new Intl.DateTimeFormat(\"en-GB\",{dayPeriod:'long'}))", "[\"at night\",[{\"type\":\"dayPeriod\",\"value\":\"at night\"}]]", DAY_PERIOD),
    ("(f=>[f.format(0),f.formatToParts(0)])(new Intl.DateTimeFormat(\"en\",{minute:'2-digit'}))", "[\"00\",[{\"type\":\"minute\",\"value\":\"00\"}]]", WIDTH),
    ("new Intl.DateTimeFormat(\"en\",{minute:'2-digit'}).resolvedOptions()", "{\"locale\":\"en\",\"calendar\":\"gregory\",\"numberingSystem\":\"latn\",\"timeZone\":\"UTC\",\"minute\":\"2-digit\"}", WIDTH),
    ("(f=>[f.format(0),f.formatToParts(0)])(new Intl.DateTimeFormat(\"en-GB\",{minute:'2-digit'}))", "[\"00\",[{\"type\":\"minute\",\"value\":\"00\"}]]", WIDTH),
    ("new Intl.DateTimeFormat(\"en-GB\",{minute:'2-digit'}).resolvedOptions()", "{\"locale\":\"en-GB\",\"calendar\":\"gregory\",\"numberingSystem\":\"latn\",\"timeZone\":\"UTC\",\"minute\":\"2-digit\"}", WIDTH),
    ("(f=>[f.format(0),f.formatToParts(0)])(new Intl.DateTimeFormat(\"en\",{second:'2-digit'}))", "[\"00\",[{\"type\":\"second\",\"value\":\"00\"}]]", WIDTH),
    ("new Intl.DateTimeFormat(\"en\",{second:'2-digit'}).resolvedOptions()", "{\"locale\":\"en\",\"calendar\":\"gregory\",\"numberingSystem\":\"latn\",\"timeZone\":\"UTC\",\"second\":\"2-digit\"}", WIDTH),
    ("(f=>[f.format(0),f.formatToParts(0)])(new Intl.DateTimeFormat(\"en-GB\",{second:'2-digit'}))", "[\"00\",[{\"type\":\"second\",\"value\":\"00\"}]]", WIDTH),
    ("new Intl.DateTimeFormat(\"en-GB\",{second:'2-digit'}).resolvedOptions()", "{\"locale\":\"en-GB\",\"calendar\":\"gregory\",\"numberingSystem\":\"latn\",\"timeZone\":\"UTC\",\"second\":\"2-digit\"}", WIDTH),
    ("new Intl.PluralRules(\"en\",{roundingPriority:'morePrecision'}).resolvedOptions()", "{\"locale\":\"en\",\"type\":\"cardinal\",\"minimumIntegerDigits\":1,\"minimumFractionDigits\":0,\"maximumFractionDigits\":3,\"minimumSignificantDigits\":1,\"maximumSignificantDigits\":21,\"pluralCategories\":[\"one\",\"other\"],\"roundingIncrement\":1,\"roundingMode\":\"halfExpand\",\"roundingPriority\":\"morePrecision\",\"trailingZeroDisplay\":\"auto\"}", PRIORITY),
    ("new Intl.PluralRules(\"en-GB\",{roundingPriority:'morePrecision'}).resolvedOptions()", "{\"locale\":\"en\",\"type\":\"cardinal\",\"minimumIntegerDigits\":1,\"minimumFractionDigits\":0,\"maximumFractionDigits\":3,\"minimumSignificantDigits\":1,\"maximumSignificantDigits\":21,\"pluralCategories\":[\"one\",\"other\"],\"roundingIncrement\":1,\"roundingMode\":\"halfExpand\",\"roundingPriority\":\"morePrecision\",\"trailingZeroDisplay\":\"auto\"}", PRIORITY),
    ("new Intl.PluralRules(\"en\",{roundingPriority:'lessPrecision'}).resolvedOptions()", "{\"locale\":\"en\",\"type\":\"cardinal\",\"minimumIntegerDigits\":1,\"minimumFractionDigits\":0,\"maximumFractionDigits\":3,\"minimumSignificantDigits\":1,\"maximumSignificantDigits\":21,\"pluralCategories\":[\"one\",\"other\"],\"roundingIncrement\":1,\"roundingMode\":\"halfExpand\",\"roundingPriority\":\"lessPrecision\",\"trailingZeroDisplay\":\"auto\"}", PRIORITY),
    ("new Intl.PluralRules(\"en-GB\",{roundingPriority:'lessPrecision'}).resolvedOptions()", "{\"locale\":\"en\",\"type\":\"cardinal\",\"minimumIntegerDigits\":1,\"minimumFractionDigits\":0,\"maximumFractionDigits\":3,\"minimumSignificantDigits\":1,\"maximumSignificantDigits\":21,\"pluralCategories\":[\"one\",\"other\"],\"roundingIncrement\":1,\"roundingMode\":\"halfExpand\",\"roundingPriority\":\"lessPrecision\",\"trailingZeroDisplay\":\"auto\"}", PRIORITY),
    ("(f=>[f.select(1),f.select(2),f.selectRange(1,2)])(new Intl.PluralRules(\"en\",{roundingIncrement:5}))", "[\"other\",\"other\",\"other\"]", INCREMENT),
    ("new Intl.PluralRules(\"en\",{roundingIncrement:5}).resolvedOptions()", "{\"locale\":\"en\",\"type\":\"cardinal\",\"minimumIntegerDigits\":1,\"minimumFractionDigits\":0,\"maximumFractionDigits\":0,\"pluralCategories\":[\"one\",\"other\"],\"roundingIncrement\":5,\"roundingMode\":\"halfExpand\",\"roundingPriority\":\"auto\",\"trailingZeroDisplay\":\"auto\"}", INCREMENT),
    ("(f=>[f.select(1),f.select(2),f.selectRange(1,2)])(new Intl.PluralRules(\"en-GB\",{roundingIncrement:5}))", "[\"other\",\"other\",\"other\"]", INCREMENT),
    ("new Intl.PluralRules(\"en-GB\",{roundingIncrement:5}).resolvedOptions()", "{\"locale\":\"en\",\"type\":\"cardinal\",\"minimumIntegerDigits\":1,\"minimumFractionDigits\":0,\"maximumFractionDigits\":0,\"pluralCategories\":[\"one\",\"other\"],\"roundingIncrement\":5,\"roundingMode\":\"halfExpand\",\"roundingPriority\":\"auto\",\"trailingZeroDisplay\":\"auto\"}", INCREMENT),
    ("String(new Intl.Locale('en-US',{variants:'fonipa'}))", "\"en-US-fonipa\"", VARIANTS),
    ("String(new Intl.Locale('en-US',{variants:'1996-fonipa'}))", "\"en-US-1996-fonipa\"", VARIANTS),
    ("String(new Intl.Locale('en-US',{variants:'fonipa-fonipa'}))", "throw RangeError: Intl locale identifier", VARIANTS),
    ("String(new Intl.Locale('en-US',{variants:'Fonipa'}))", "\"en-US-fonipa\"", VARIANTS),
    ("String(new Intl.Locale('en-US',{variants:'a'}))", "throw RangeError: Intl locale identifier", VARIANTS),
    ("String(new Intl.Locale('en-US',{variants:null}))", "throw RangeError: Intl variants", VARIANTS),
    ("String(new Intl.Locale('en-US',{variants:{}}))", "throw RangeError: Intl locale identifier", VARIANTS),
    ("new Intl.Locale('en-Latn-US-fonipa-u-ca-gregory-co-phonebk-hc-h23-kf-upper-kn-nu-latn-fw-mon').variants", "\"fonipa\"", VARIANTS),
    ("Intl.supportedValuesOf(\"timeZone\").includes('UTC')", "true", UTC),
    ("(f=>[f.format('-1e-400'),f.formatToParts('-1e-400')])(new Intl.NumberFormat(\"en\",{notation:'compact'}))", "[\"-0\",[{\"type\":\"minusSign\",\"value\":\"-\"},{\"type\":\"integer\",\"value\":\"0\"}]]", ZERO),
    ("(f=>[f.format('0.0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000001'),f.formatToParts('0.0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000001')])(new Intl.NumberFormat(\"en\",{notation:'compact'}))", "[\"0\",[{\"type\":\"integer\",\"value\":\"0\"}]]", ZERO),
    ("(f=>[f.format('-1e-400'),f.formatToParts('-1e-400')])(new Intl.NumberFormat(\"en\",{notation:'scientific'}))", "[\"-0E0\",[{\"type\":\"minusSign\",\"value\":\"-\"},{\"type\":\"integer\",\"value\":\"0\"},{\"type\":\"exponentSeparator\",\"value\":\"E\"},{\"type\":\"exponentInteger\",\"value\":\"0\"}]]", ZERO),
    ("(f=>[f.format('0.0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000001'),f.formatToParts('0.0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000001')])(new Intl.NumberFormat(\"en\",{notation:'scientific'}))", "[\"0E0\",[{\"type\":\"integer\",\"value\":\"0\"},{\"type\":\"exponentSeparator\",\"value\":\"E\"},{\"type\":\"exponentInteger\",\"value\":\"0\"}]]", ZERO),
    ("(f=>[f.format('-1e-400'),f.formatToParts('-1e-400')])(new Intl.NumberFormat(\"en\",{maximumSignificantDigits:2}))", "[\"-0\",[{\"type\":\"minusSign\",\"value\":\"-\"},{\"type\":\"integer\",\"value\":\"0\"}]]", ZERO),
    ("(f=>[f.format('0.0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000001'),f.formatToParts('0.0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000001')])(new Intl.NumberFormat(\"en\",{maximumSignificantDigits:2}))", "[\"0\",[{\"type\":\"integer\",\"value\":\"0\"}]]", ZERO),
    ("(f=>[f.format('-1e-400'),f.formatToParts('-1e-400')])(new Intl.NumberFormat(\"en-GB\",{notation:'compact'}))", "[\"-0\",[{\"type\":\"minusSign\",\"value\":\"-\"},{\"type\":\"integer\",\"value\":\"0\"}]]", ZERO),
    ("(f=>[f.format('0.0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000001'),f.formatToParts('0.0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000001')])(new Intl.NumberFormat(\"en-GB\",{notation:'compact'}))", "[\"0\",[{\"type\":\"integer\",\"value\":\"0\"}]]", ZERO),
    ("(f=>[f.format('-1e-400'),f.formatToParts('-1e-400')])(new Intl.NumberFormat(\"en-GB\",{notation:'scientific'}))", "[\"-0E0\",[{\"type\":\"minusSign\",\"value\":\"-\"},{\"type\":\"integer\",\"value\":\"0\"},{\"type\":\"exponentSeparator\",\"value\":\"E\"},{\"type\":\"exponentInteger\",\"value\":\"0\"}]]", ZERO),
    ("(f=>[f.format('0.0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000001'),f.formatToParts('0.0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000001')])(new Intl.NumberFormat(\"en-GB\",{notation:'scientific'}))", "[\"0E0\",[{\"type\":\"integer\",\"value\":\"0\"},{\"type\":\"exponentSeparator\",\"value\":\"E\"},{\"type\":\"exponentInteger\",\"value\":\"0\"}]]", ZERO),
    ("(f=>[f.format('-1e-400'),f.formatToParts('-1e-400')])(new Intl.NumberFormat(\"en-GB\",{maximumSignificantDigits:2}))", "[\"-0\",[{\"type\":\"minusSign\",\"value\":\"-\"},{\"type\":\"integer\",\"value\":\"0\"}]]", ZERO),
    ("(f=>[f.format('0.0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000001'),f.formatToParts('0.0000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000001')])(new Intl.NumberFormat(\"en-GB\",{maximumSignificantDigits:2}))", "[\"0\",[{\"type\":\"integer\",\"value\":\"0\"}]]", ZERO),
];

fn realm_for(source: &str, inputs: SessionInputs) -> Result<Realm, String> {
    let module = parse(
        source,
        Mode::Module,
        &Options {
            declared_locales: true,
            ..Options::default()
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    let artifact = compile_artifact(&module).map_err(|e| format!("{e:?}"))?;
    let program = verify_with_units(&artifact.encode(), artifact.required_units)
        .map_err(|e| format!("{e:?}"))?;
    let limits = Limits {
        call_fuel: 1 << 36,
        task_fuel: 1 << 36,
        ..Limits::default()
    };
    let mut realm = Realm::with_builtins(limits, inputs, &BigIntTypedArrays)
        .with_bigint_provider(&BigInts)
        .with_intl(&exact_js_intl::EN_AND_GB);
    if artifact.required_units & BuiltinUnit::Normalize as u32 != 0 {
        realm = realm.with_normalizer(&exact_js_normalize::Unicode18);
    }
    if artifact.required_units & BuiltinUnit::RegExpProperties as u32 != 0 {
        realm = realm.with_regexp(&exact_js_regexp::REGEXP_WITH_PROPERTIES);
    } else if artifact.required_units & BuiltinUnit::RegExp as u32 != 0 {
        realm = realm.with_regexp(&exact_js_regexp::RegExp);
    }
    realm.load(program).map_err(|e| format!("{e:?}"))?;
    Ok(realm)
}

fn program(sources: &[&str]) -> String {
    let mut source = String::from("export function main(){return JSON.stringify([");
    for case in sources {
        source.push_str("(function(){try{return JSON.stringify((");
        source.push_str(case);
        source.push_str(
            ")) ?? 'undefined';}catch(e){return 'throw '+(e&&e.name)+': '+(e&&e.message)}})(),",
        );
    }
    source.push_str("])}");
    source
}

fn run(sources: &[&str]) -> Result<Vec<String>, String> {
    let mut realm = realm_for(&program(sources), SessionInputs::default())?;
    match realm.start_call("main", &[], &[], &Shape::String, &mut LocalHost) {
        CallOutcome::Settled(Ok(value)) => {
            serde_json::from_str(value.as_str().unwrap()).map_err(|e| e.to_string())
        }
        other => Err(format!("{other:?}")),
    }
}

/// Runs every case, falling back to one realm per case when a batch does not settle, so one
/// trap or refusal names its own case.
pub fn answers(sources: &[&str]) -> Vec<String> {
    let mut out = Vec::with_capacity(sources.len());
    for batch in sources.chunks(32) {
        match run(batch) {
            Ok(answers) => out.extend(answers),
            Err(_) => {
                for case in batch {
                    out.push(match run(&[case]) {
                        Ok(mut answer) => answer.remove(0),
                        Err(error) => format!("unsettled {error}"),
                    })
                }
            }
        }
    }
    out
}

#[derive(Default)]
struct Count {
    calls: usize,
    equal: usize,
    throws_alike: usize,
    engine_only: usize,
    missing: usize,
    constructor: usize,
    different: usize,
    declared: usize,
    pinned: usize,
}

fn thrown(answer: &str) -> Option<&str> {
    let rest = answer.strip_prefix("throw ")?;
    Some(rest.split_once(':').map_or(rest, |(name, _)| name))
}

#[test]
fn intl_pinned_reference() {
    let cases: Vec<(String, String, String, String)> = serde_json::from_str(REFERENCE).unwrap();
    let sources: Vec<&str> = cases.iter().map(|c| c.1.as_str()).collect();
    let actual = answers(&sources);
    let mut counts = BTreeMap::<String, Count>::new();
    let mut findings = Vec::new();
    // Every [string, parts] answer: the parts' values joined are the string.
    let mut joined = 0;
    for ((_, source, ..), actual) in cases.iter().zip(&actual) {
        let Ok(serde_json::Value::Array(pair)) = serde_json::from_str::<serde_json::Value>(actual)
        else {
            continue;
        };
        if let [serde_json::Value::String(text), serde_json::Value::Array(parts), ..] = &pair[..] {
            let values: Option<String> = parts
                .iter()
                .map(|p| p.get("value").and_then(|v| v.as_str()))
                .collect();
            if let Some(values) = values {
                joined += 1;
                if &values != text {
                    findings.push(format!(
                        "parts\t{source}\n string {text:?}\n parts  {values:?}"
                    ));
                }
            }
        }
    }
    println!("format and parts compared: {joined}");
    assert!(joined > 1000, "too few format and parts answers: {joined}");
    let mut used = vec![false; DECLARED.len()];
    for ((site, source, reference, mode), actual) in cases.iter().zip(&actual) {
        let count = counts.entry(site.clone()).or_default();
        count.calls += 1;
        if let Some((_, expected, _)) = PINNED.iter().find(|(s, ..)| s == source) {
            if actual == expected {
                count.pinned += 1;
                continue;
            }
        }
        // ECMA-402 joins the parts into the string, and CLDR's time patterns hold U+202F. The
        // reference engine replaces it with U+0020 in `format` alone; this unit keeps it in both.
        if actual.contains('\u{202f}')
            && actual.replace('\u{202f}', " ") == reference.replace('\u{202f}', " ")
        {
            count.pinned += 1;
            continue;
        }
        let kind = match (thrown(reference), thrown(actual)) {
            (Some(a), Some(b)) if a == b => {
                count.throws_alike += 1;
                continue;
            }
            (Some(_), Some(_)) => "constructor",
            (None, Some(_)) => "engine-only exception",
            (Some(_), None) => "missing exception",
            (None, None) if mode == "t" || actual == reference => {
                count.equal += 1;
                continue;
            }
            (None, None) if actual.starts_with("unsettled") => "unsettled",
            (None, None) => "answer",
        };
        let declared = DECLARED.iter().position(|(prefix, fragment, message, _)| {
            site.starts_with(prefix)
                && source.contains(fragment)
                && kind == "engine-only exception"
                && actual.contains(message)
        });
        if let Some(index) = declared {
            used[index] = true;
            count.declared += 1;
            continue;
        }
        match kind {
            "constructor" => count.constructor += 1,
            "engine-only exception" => count.engine_only += 1,
            "missing exception" => count.missing += 1,
            _ => count.different += 1,
        }
        findings.push(format!(
            "{kind}\t{site}\t{source}\n reference {reference}\n actual    {actual}"
        ));
    }
    println!("site\tcalls\tequal\tthrows alike\tengine-only\tmissing\tconstructor\tanswer\tdeclared\tpinned");
    let mut total = Count::default();
    for (site, c) in &counts {
        println!(
            "{site}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            c.calls,
            c.equal,
            c.throws_alike,
            c.engine_only,
            c.missing,
            c.constructor,
            c.different,
            c.declared,
            c.pinned
        );
        total.calls += c.calls;
        total.equal += c.equal;
        total.throws_alike += c.throws_alike;
        total.engine_only += c.engine_only;
        total.missing += c.missing;
        total.constructor += c.constructor;
        total.different += c.different;
        total.declared += c.declared;
        total.pinned += c.pinned;
    }
    println!(
        "total\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
        total.calls,
        total.equal,
        total.throws_alike,
        total.engine_only,
        total.missing,
        total.constructor,
        total.different,
        total.declared,
        total.pinned
    );
    if let Ok(path) = std::env::var("EXACT_INTL_FINDINGS") {
        std::fs::write(path, findings.join("\n")).unwrap();
    }
    for (index, (prefix, fragment, ..)) in DECLARED.iter().enumerate() {
        assert!(
            used[index],
            "declared row {prefix} {fragment:?} matched nothing"
        );
    }
    assert!(
        total.calls == cases.len()
            && (total.equal + total.throws_alike + total.pinned) * 10 >= total.calls * 9,
        "fewer than nine in ten calls were compared and agreed"
    );
    let unused: Vec<_> = PINNED
        .iter()
        .filter(|(source, ..)| !sources.contains(source))
        .collect();
    assert!(unused.is_empty(), "pinned rows without a case: {unused:?}");
    assert!(
        findings.is_empty(),
        "{} findings\n{}",
        findings.len(),
        findings.join("\n")
    );
}

/// Live, forked and restored realms: an image taken before each batch's call, and inside a
/// segment iterator between its steps, gives the same answers, fuel and charge.
#[test]
fn live_forked_and_restored_realms_answer_alike() {
    let cases: Vec<(String, String, String, String)> = serde_json::from_str(REFERENCE).unwrap();
    let mut findings = Vec::new();
    let mut batches = 0;
    let iterator = "let it; export function start(){ it = new Intl.Segmenter('en').segment('a\\u0301b\\u{1F469}\\u200D\\u{1F680}c')[Symbol.iterator](); return it.next().value.segment; } export function step(){ const r = it.next(); return r.done ? 'done' : r.value.segment + r.value.index; }";
    let sources: Vec<String> = cases
        .chunks(32)
        .map(|batch| program(&batch.iter().map(|c| c.1.as_str()).collect::<Vec<_>>()))
        .chain([iterator.to_owned()])
        .collect();
    for source in &sources {
        let mut live = realm_for(source, SessionInputs::default()).unwrap();
        let steps: &[&str] = if source == iterator {
            &["start", "step", "step", "step", "step"]
        } else {
            &["main"]
        };
        let mut turn = |realm: &mut Realm, name: &str| {
            let before = (realm.fuel_spent(), realm.charged_bytes());
            let answer = match realm.start_call(name, &[], &[], &Shape::String, &mut LocalHost) {
                CallOutcome::Settled(Ok(value)) => value.as_str().unwrap().to_owned(),
                other => format!("{other:?}"),
            };
            (answer, realm.fuel_spent() - before.0, realm.charged_bytes())
        };
        for (index, name) in steps.iter().enumerate() {
            // An image before every call: the iterator's is taken between its steps.
            let snapshot = live.snapshot().unwrap();
            let mut fork = Realm::fork(&snapshot).unwrap();
            let mut restored = live
                .restore_in_session(&Realm::encode_snapshot(&snapshot), live_limits(), None)
                .unwrap();
            let expected = turn(&mut live, name);
            for (label, other) in [("fork", &mut fork), ("restore", &mut restored)] {
                let actual = turn(other, name);
                if actual != expected {
                    findings.push(format!(
                        "{label} at step {index} of batch {batches}: {:?} / live {:?}",
                        (&actual.0[..actual.0.len().min(80)], actual.1, actual.2),
                        (
                            &expected.0[..expected.0.len().min(80)],
                            expected.1,
                            expected.2
                        )
                    ));
                }
            }
        }
        batches += 1;
    }
    println!("batches {batches}, findings {}", findings.len());
    assert!(findings.is_empty(), "{}", findings.join("\n"));
}

fn live_limits() -> Limits {
    Limits {
        call_fuel: 1 << 36,
        task_fuel: 1 << 36,
        ..Limits::default()
    }
}
