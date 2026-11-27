#![forbid(unsafe_code)]
//! The unit's own grammar, limits and protocol edges, through programs.

use exact_js_compile::compile_and_verify;
use exact_js_regexp::REGEXP_WITH_PROPERTIES;
use exact_js_syntax::Mode;
use exact_js_vm::Realm;
use exact_js_vm_api::{
    CallOutcome, EncodedSnapshot, Failure, Host, HostArg, JsRealm, Limits, RequestId, Shape, Value,
};
use sha2::{Digest, Sha256};

struct Local;
impl Host for Local {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        panic!("unexpected host request");
    }
    fn call_sync(&mut self, _: u32, _: Vec<HostArg>) -> Result<exact_js_vm_api::HostValue, String> {
        panic!("unexpected synchronous host operation")
    }
}

fn realm(source: &str, limits: Limits) -> Realm {
    let (_, code) = compile_and_verify::<Realm>(source, Mode::Module, &Default::default()).unwrap();
    let mut realm = Realm::new(limits, Default::default()).with_regexp(&REGEXP_WITH_PROPERTIES);
    realm.load(code).unwrap();
    realm
}

fn call(realm: &mut Realm, name: &str, args: &[Value]) -> CallOutcome {
    let shapes = vec![Shape::String; args.len()];
    realm.start_call(name, args, &shapes, &Shape::String, &mut Local)
}

fn text(s: &str) -> CallOutcome {
    CallOutcome::Settled(Ok(Value::str(s)))
}

/// Each expression's `String` value, or `threw` and the error's name.
fn evaluate(cases: &[(&str, &str)]) -> Vec<String> {
    let mut source = String::new();
    for (i, (expression, _)) in cases.iter().enumerate() {
        source += &format!(
            "export function c{i}() {{ try {{ return String({expression}); }} catch (e) {{ return 'threw ' + e.constructor.name; }} }}\n"
        );
    }
    let mut r = realm(&source, Limits::default());
    let mut failures = Vec::new();
    for (i, &(expression, expected)) in cases.iter().enumerate() {
        let outcome = call(&mut r, &format!("c{i}"), &[]);
        if outcome != text(expected) {
            failures.push(format!("{expression}: {outcome:?}, not {expected}"));
        }
    }
    failures
}

const GRAMMAR: &[(&str, &str)] = &[
    // The unit's own grammar errors, through the constructor.
    ("new RegExp('[z-a]')", "threw SyntaxError"),
    ("new RegExp('a', 'gg')", "threw SyntaxError"),
    ("new RegExp('a{3,2}')", "threw SyntaxError"),
    ("new RegExp('(?<x>a)(?<x>b)')", "threw SyntaxError"),
    ("new RegExp('(?<x>a)|(?<x>b)').exec('b').groups.x", "b"),
    // A quantifier takes one `?` and nothing more.
    ("new RegExp('a' + '?'.repeat(50000))", "threw SyntaxError"),
    ("new RegExp('a*??')", "threw SyntaxError"),
    // 128 nested groups compile; the 129th level is a catchable error.
    ("new RegExp('('.repeat(128) + ')'.repeat(128)).exec('').length", "129"),
    ("new RegExp('(?:'.repeat(129) + ')'.repeat(129))", "threw SyntaxError"),
    ("new RegExp('(?<=(?=a*'.repeat(64) + '))'.repeat(64)).test('')", "true"),
    // Annex B \c: digits and `_` are class control letters only without
    // `u`, and a bare `\c` is `\` with `c` beginning the next term.
    ("new RegExp('[\\\\c1]', 'u')", "threw SyntaxError"),
    ("/[\\c1]/.test('\\x11')", "true"),
    ("/[\\c_]/.test('\\x1f')", "true"),
    ("/^\\c*$/.test('\\\\')", "true"),
    ("/^\\c*$/.test('\\\\cc')", "true"),
    ("/^\\c$/.test('\\\\c')", "true"),
    ("/[\\c]/.test('c')", "true"),
    // Property names and values match the specification's spelling only.
    ("new RegExp('\\\\p{letter}', 'u')", "threw SyntaxError"),
    ("new RegExp('\\\\p{L}', 'u').test('a')", "true"),
    // In Unicode mode an index inside a pair is matched from the pair and
    // reported from the index.
    (
        "(() => { const r = /./yu; r.lastIndex = 1; const m = r.exec('\\uD83D\\uDE00'); return [m.index, m[0].length, r.lastIndex].join(); })()",
        "1,1,2",
    ),
    ("(() => { const r = /\\uDE00/gu; r.lastIndex = 1; return r.exec('\\uD83D\\uDE00'); })()", "null"),
    // A greedy single-character loop gives characters back in either
    // direction.
    ("/^(a*)ab$/.exec('aaaab')[1]", "aaa"),
    ("/^.*?(\\w*)c/.exec('abc')[1]", "ab"),
    ("/(?<=^a{2,}b)c/.exec('aaabc').index", "4"),
    ("/^(?:\\uD83D\\uDE00)*\\uD83D\\uDE00$/u.test('\\uD83D\\uDE00\\uD83D\\uDE00')", "true"),
    ("/^.*\\uDE00$/u.test('\\uD83D\\uDE00')", "false"),
    ("/^[a-c]{2,3}c$/.exec('abcc')[0]", "abcc"),
    // A matchAll iterator is finished after a throw.
    (
        "(() => { const r = /a/g; let n = 0; r.constructor = { [Symbol.species]: function (s, f) { const m = new RegExp(s, f); m.exec = function () { n++; throw new Error('x'); }; return m; } }; const it = r[Symbol.matchAll]('aa'); try { it.next(); } catch (e) {} return [it.next().done, n].join(); })()",
        "true,1",
    ),
    // A function replacer is called for every result, then dropped if the
    // index went back.
    (
        "(() => { const r = /./g; let calls = 0; let i = 0; r.exec = function () { i++; if (i === 1) return { index: 1, length: 1, 0: 'b' }; if (i === 2) return { index: 0, length: 1, 0: 'a' }; return null; }; const out = r[Symbol.replace]('abc', () => { calls++; return 'X'; }); return out + calls; })()",
        "aXc2",
    ),
    // Without a $<name> the template still coerces groups with ToObject.
    (
        "(() => { const r = /./; r.exec = () => ({ length: 1, 0: '', index: 0, groups: null }); return r[Symbol.replace]('bar', ''); })()",
        "threw TypeError",
    ),
];

#[test]
fn seeded_grammar_limits_and_protocol_edges() {
    let failures = evaluate(GRAMMAR);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    // Seed: the opposite results are refused by the same check.
    let seeded: Vec<(&str, &str)> = vec![
        ("new RegExp('\\\\p{letter}', 'u').test('a')", "true"),
        (
            "new RegExp('('.repeat(128) + ')'.repeat(128)).exec('').length",
            "threw SyntaxError",
        ),
        ("/^\\c*$/.test('\\\\')", "false"),
    ];
    assert_eq!(evaluate(&seeded).len(), seeded.len());
}

#[test]
fn seeded_depth_error_leaves_the_realm_live() {
    let mut r = realm(
        "export function deep(n) { try { new RegExp('('.repeat(+n) + ')'.repeat(+n)); return 'ok'; } catch (e) { return e.constructor.name; } }",
        Limits::default(),
    );
    assert_eq!(
        call(&mut r, "deep", &[Value::str("129")]),
        text("SyntaxError")
    );
    assert!(!r.is_retired());
    assert_eq!(call(&mut r, "deep", &[Value::str("128")]), text("ok"));
    // Seed: a depth the parser refuses leaves the next call working.
    assert_ne!(call(&mut r, "deep", &[Value::str("129")]), text("ok"));
}

#[test]
fn seeded_nesting_recursion_is_bounded_on_a_small_stack() {
    // The parser, the compiler and the tree's drop recurse once a level;
    // 128 levels of every group kind, with the realm's own work, need under
    // 128 KiB in a release build and under 1 MiB in a development build.
    let source = "export function f() { const p = '(?:(?<=(?=(a)*)b?)'.repeat(32) + ')'.repeat(32) + '|' + '((?=x+))'.repeat(1) ; const q = '(?:'.repeat(127) + '(a)' + ')?'.repeat(127); return String(new RegExp(p).test('b') + ',' + new RegExp(q).test('aaa')); }";
    let outcome = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || {
            let mut r = realm(source, Limits::default());
            format!("{:?}", call(&mut r, "f", &[]))
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(outcome, format!("{:?}", text("true,true")));
}

#[test]
fn seeded_greedy_loop_keeps_one_frame_at_a_million_characters() {
    let limits = Limits {
        call_fuel: 200_000_000,
        ..Limits::default()
    };
    let mut r = realm(
        r#"export function line(s) { return String(/^(.*)$/.test(s) && /^[^"]*$/.test(s) && /^a*$/.test(s)); }
        export function alternation(s) { return String(/^(?:a|b)*$/.test(s)); }"#,
        limits,
    );
    let input = Value::from("a".repeat(1_000_000));
    assert_eq!(
        call(&mut r, "line", std::slice::from_ref(&input)),
        text("true")
    );
    // Seed: a loop over an alternation still keeps a frame a character and
    // meets the default cap.
    assert_eq!(
        call(&mut r, "alternation", &[input]),
        CallOutcome::Settled(Err(Failure::Limit(exact_js_vm_api::LimitKind::Heap)))
    );
}

/// The digest `generate_properties.py` recorded for what it wrote.
fn table_matches_its_digest(table: &[u8], recorded: &str) -> bool {
    let digest: String = Sha256::digest(table)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    recorded.split_whitespace().next() == Some(digest.as_str())
}

#[test]
fn seeded_property_table_is_the_generated_one() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
    let table = std::fs::read(dir.join("properties.txt")).unwrap();
    let recorded = std::fs::read_to_string(dir.join("properties.sha256")).unwrap();
    assert!(table_matches_its_digest(&table, &recorded));
    // Seed: one edited byte is refused.
    let mut edited = table.clone();
    edited[100] = if edited[100] == b'0' { b'1' } else { b'0' };
    assert!(!table_matches_its_digest(&edited, &recorded));
}

fn reseal(mut snapshot: EncodedSnapshot) -> EncodedSnapshot {
    snapshot.digest = Sha256::digest(&snapshot.bytes).into();
    snapshot
}

#[test]
fn seeded_corrupt_program_bytes_throw_and_never_panic() {
    let source = r#"let r;
        export function make() { r = /(a|b)*c(?<n>d)\1/g; return 'made'; }
        export function run() {
            try { r.lastIndex = 0; return String(r.exec('xabcdb')); }
            catch (e) { return 'threw ' + e.constructor.name; }
        }"#;
    let mut live = realm(source, Limits::default());
    assert_eq!(call(&mut live, "make", &[]), text("made"));
    assert_eq!(call(&mut live, "run", &[]), text("abcdb,b,d"));
    let encoded = Realm::encode_snapshot(&live.snapshot().unwrap());
    // The program: two captures, the named flag, one counted loop, then the
    // byte length of its rows of seven words, the rows, and the name record.
    let marker = [2, 0, 0, 0x80, 1, 0, 0, 0];
    let at = encoded
        .bytes
        .windows(8)
        .position(|w| w == marker)
        .expect("the program's header");
    assert_eq!(
        encoded.bytes[at + 8..].windows(8).position(|w| w == marker),
        None
    );
    let rows = u32::from_le_bytes(encoded.bytes[at + 8..at + 12].try_into().unwrap()) as usize;
    assert_eq!(rows % 28, 0);
    let program = at..at + 12 + rows + 10;
    let mut corruptions = Vec::new();
    for i in program.clone() {
        for value in [0x00, 0xff, 0x7f] {
            let mut bytes = encoded.bytes.clone();
            if bytes[i] != value {
                bytes[i] = value;
                corruptions.push(bytes);
            }
        }
    }
    // A shortened program as its reader sees it: the rows' length cut.
    for cut in (0..rows).step_by(4) {
        let mut bytes = encoded.bytes.clone();
        bytes[at + 8..at + 12].copy_from_slice(&(cut as u32).to_le_bytes());
        corruptions.push(bytes);
    }
    let (mut threw, mut ran, mut limited, mut refused) = (0, 0, 0, 0);
    for bytes in &corruptions {
        let snapshot = reseal(EncodedSnapshot {
            bytes: bytes.clone(),
            digest: [0; 32],
        });
        let Ok(mut restored) = live.restore_in_session(&snapshot, Limits::default(), None) else {
            refused += 1;
            continue;
        };
        match call(&mut restored, "run", &[]) {
            CallOutcome::Settled(Ok(v)) if format!("{v:?}").contains("threw") => threw += 1,
            CallOutcome::Settled(Ok(_)) => ran += 1,
            CallOutcome::Settled(Err(Failure::Limit(_))) => limited += 1,
            other => panic!("{other:?}"),
        }
    }
    eprintln!(
        "{} corruptions: {threw} threw, {ran} ran, {limited} hit a limit, {refused} refused at restore",
        corruptions.len()
    );
    // Every corruption was restored and reached the matcher, and at least a
    // quarter are caught by the program's own checks (a changed operand that
    // still decodes runs as another program).
    assert_eq!(refused, 0);
    assert!(
        threw * 4 > corruptions.len(),
        "{threw} of {}",
        corruptions.len()
    );
}
