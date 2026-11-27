use exact_js_compile::compile_and_verify;
use exact_js_regexp::{RegExp, REGEXP_WITH_PROPERTIES};
use exact_js_syntax::Mode;
use exact_js_vm::Realm;
use exact_js_vm_api::{
    BuiltinUnit, CallOutcome, Failure, Host, HostArg, JsRealm, Limits, RequestId, Shape, Value,
};
use sha2::{Digest, Sha256};

struct Local;
impl Host for Local {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        panic!("unexpected host request");
    }

    fn call_sync(
        &mut self,
        op: u32,
        _: Vec<HostArg>,
    ) -> Result<exact_js_vm_api::HostValue, String> {
        panic!("unexpected synchronous host operation {op}")
    }
}

fn compile(source: &str) -> (u32, exact_js_vm::VerifiedBytecode) {
    let (artifact, bytecode) =
        compile_and_verify::<Realm>(source, Mode::Module, &Default::default()).unwrap();
    (artifact.required_units, bytecode)
}

fn check(r: &mut Realm, name: &str) {
    assert_eq!(
        r.start_call(name, &[], &[], &Shape::Bool, &mut Local),
        CallOutcome::Settled(Ok(Value::Bool(true))),
        "{name}"
    );
}

#[test]
fn seeded_literal_does_not_call_the_global_and_replays() {
    let (units, program) = compile(
        r#"
        let saved;
        export function open() {
            const RegExp = () => { throw 'literal called RegExp'; };
            saved = /(a|ab)+?c/g;
            const m = saved.exec("xxabac yyac");
            return m[0] === "abac" && m[1] === "a" && m.index === 2 &&
                m.input === "xxabac yyac" && saved.lastIndex === 6;
        }
        export function advance() {
            return saved.test("xxabac yyac") && saved.lastIndex === 11 &&
                saved.exec("xxabac yyac") === null && saved.lastIndex === 0;
        }
    "#,
    );
    assert_ne!(units & BuiltinUnit::RegExp as u32, 0);
    let mut bare = Realm::new(Limits::default(), Default::default());
    let before = Realm::encode_snapshot(&bare.snapshot().unwrap());
    assert!(
        matches!(bare.load(program.clone()), Err(Failure::Refused(e))
        if e.code == "builtin.unlinked" && e.message.contains("RegExp"))
    );
    assert_eq!(
        before.bytes,
        Realm::encode_snapshot(&bare.snapshot().unwrap()).bytes
    );

    let mut live = Realm::new(Limits::default(), Default::default()).with_regexp(&RegExp);
    live.load(program).unwrap();
    check(&mut live, "open");
    let snapshot = live.snapshot().unwrap();
    let encoded = Realm::encode_snapshot(&snapshot);
    let mut fork = Realm::fork(&snapshot).unwrap();
    let mut restored = live
        .restore_in_session(&encoded, Limits::default(), None)
        .unwrap();
    let mut expected = None;
    for branch in [&mut live, &mut fork, &mut restored] {
        check(branch, "advance");
        let result = (
            branch.fuel_spent(),
            branch.charged_bytes(),
            Realm::encode_snapshot(&branch.snapshot().unwrap()).bytes,
        );
        assert_eq!(&result, expected.get_or_insert_with(|| result.clone()));
    }
    // A pattern-carrying program first appears in envelope 16; the same bytes
    // labelled 15 are refused.
    let mut older = encoded;
    older.bytes[4] = 15;
    older.digest = Sha256::digest(&older.bytes).into();
    let refused = live.restore_in_session(&older, Limits::default(), None);
    assert!(
        matches!(&refused, Err(e) if e.message.contains("invalid record layout")),
        "{:?}",
        refused.err()
    );
}

#[test]
fn seeded_constructor_grammar_and_last_index() {
    let (_, program) = compile(
        r#"
        export function run() {
            const r = new RegExp("a(?=b)(b)\\1", "ig");
            const m = r.exec("XXAbB");
            if (!m || m[0] !== "AbB" || m[1] !== "b" || r.lastIndex !== 5) return false;
            if (r.source !== "a(?=b)(b)\\1" || r.flags !== "gi" ||
                r.toString() !== "/a(?=b)(b)\\1/gi") return false;
            if (RegExp(r) !== r || new RegExp(r) === r) return false;
            try { new RegExp("("); } catch (e) { return e instanceof SyntaxError; }
            return false;
        }
    "#,
    );
    let mut realm =
        Realm::new(Limits::default(), Default::default()).with_regexp(&REGEXP_WITH_PROPERTIES);
    realm.load(program).unwrap();
    check(&mut realm, "run");
}

#[test]
fn seeded_bad_literal_is_a_parse_error() {
    for pattern in ["/[z-a]/", "/a/gg", "/a{3,2}/", "/(?<x>a)(?<x>b)/"] {
        let source = format!("export const r = {pattern};");
        let errors =
            exact_js_syntax::analyze(&source, Mode::Module, &Default::default()).unwrap_err();
        assert_eq!(errors[0].code, "e6.syntax", "{pattern}");
    }
}

#[test]
fn seeded_backtracking_cannot_exceed_fuel_or_heap() {
    let (_, program) = compile(
        r#"
        let slow, deep;
        export function open() {
            slow = /^(a|aa)*b$/;
            // Each iteration of a loop over an alternation keeps a frame.
            deep = /^(?:a|b)*$/;
            return true;
        }
        export function exhaust() {
            try { slow.test("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"); }
            catch (_) { return true; }
            return false;
        }
        export function descend(input) { return deep.test(input); }
    "#,
    );
    for (export, limits, limit) in [
        (
            "exhaust",
            Limits {
                call_fuel: 16_000,
                ..Limits::default()
            },
            exact_js_vm_api::LimitKind::Fuel,
        ),
        (
            "descend",
            Limits {
                heap_bytes: 512 << 10,
                ..Limits::default()
            },
            exact_js_vm_api::LimitKind::Heap,
        ),
    ] {
        let mut realm = Realm::new(limits, Default::default()).with_regexp(&RegExp);
        realm.load(program.clone()).unwrap();
        check(&mut realm, "open");
        let fuel = realm.fuel_spent();
        let string = Value::from("a".repeat(8192));
        let (values, shapes) = if export == "exhaust" {
            (&[][..], &[][..])
        } else {
            (
                std::slice::from_ref(&string),
                std::slice::from_ref(&Shape::String),
            )
        };
        let result = realm.start_call(export, values, shapes, &Shape::Bool, &mut Local);
        assert_eq!(result, CallOutcome::Settled(Err(Failure::Limit(limit))));
        assert!(realm.is_retired());
        if export == "exhaust" {
            assert_eq!(realm.fuel_spent() - fuel, limits.call_fuel);
        }
    }
}

#[test]
fn seeded_pattern_protocol_observes_species_and_replacements() {
    let (_, program) = compile(
        r#"
        export function run() {
            const r = /a(b)?/g;
            if ("ab a".replace(r, "[$1:$&]") !== "[b:ab] [:a]") throw "replacement pattern";
            if ("ab a".replaceAll(r, (m, b, i, input) => String(i) + b + m + input.length)
                !== "0bab4 3undefineda4") throw "functional replacement";
            if ("xaby".split(r).join(":") !== "x:b:y") throw "split captures";
            const method = { [Symbol.match](s) { return s; } };
            const input = { toString() { throw "converted before hook"; } };
            if (String.prototype.match.call(input, method) !== input) throw "custom match receiver";
            r.lastIndex = 3;
            let created = "";
            r.constructor = { [Symbol.species]: function (original, flags) {
                created += (original === r) + flags;
                return new RegExp(original, flags);
            }};
            const iterator = "ab a".matchAll(r);
            if (created !== "trueg" || r.lastIndex !== 3 || iterator[Symbol.iterator]() !== iterator)
                throw "species creation";
            const first = iterator.next();
            if (first.done || first.value.index !== 3 || first.value[0] !== "a" || !iterator.next().done)
                throw "matchAll advancement";
            r.lastIndex = -0;
            return "xaby".search(r) === 1 && Object.is(r.lastIndex, -0);
        }
    "#,
    );
    let mut realm =
        Realm::new(Limits::default(), Default::default()).with_regexp(&REGEXP_WITH_PROPERTIES);
    realm.load(program).unwrap();
    check(&mut realm, "run");
}

#[test]
fn seeded_unicode_matches_code_points_and_keeps_utf16_offsets() {
    let (_, program) = compile(
        r#"
        export function run() {
            const re = /\u{10400}(\u{1f600})\1/giu;
            const input = "q\u{10428}😀😀";
            const m = re.exec(input);
            if (m.index !== 1 || m[1] !== "😀" || re.lastIndex !== 7) return false;
            if (!/^[\u212a]$/iu.test("k") || /[^A-Z]/iu.test("K") || !/\w/iu.test("ſ"))
                return false;
            if (!/^\uD83D\uDE00$/u.test("😀") || "😀".match(/(?:)/gu).length !== 2)
                return false;
            try { new RegExp("\\u{110000}", "u"); }
            catch (e) { return e instanceof SyntaxError; }
            return false;
        }
    "#,
    );
    let mut realm = Realm::new(Limits::default(), Default::default()).with_regexp(&RegExp);
    realm.load(program).unwrap();
    check(&mut realm, "run");
}

#[test]
fn seeded_lookbehind_captures_and_indices_follow_match_direction() {
    let (_, program) = compile(
        r#"
        const r = /(?<=(?<first>[ab]+)(?<second>[bc]+))./dsy;
        export function run() {
            r.lastIndex = 3;
            const m = r.exec("abc\n");
            if (!m || m[0] !== "\n" || m.groups.first !== "a" || m.groups.second !== "bc")
                throw "backward capture order";
            if (r.lastIndex !== 4 || r.flags !== "dsy" || Object.getPrototypeOf(m.groups) !== null)
                throw "sticky index, flags, or groups prototype";
            if (m.indices[0].join(":") !== "3:4" || m.indices.groups.first !== m.indices[1] ||
                m.indices.groups.second.join(":") !== "1:3")
                throw "indices";
            const alternative = /(?:(?<n>a)|(?<n>b))\k<n>/u;
            if (alternative.exec("bb").groups.n !== "b" || /(?<\u{2118}>a)/u.exec("a").groups.℘ !== "a")
                throw "named backreferences or identifier";
            if ("abc\n".replace(r, "$<first>") !== "abc\n") throw "sticky miss";
            return r.lastIndex === 0 && /(?<!x)a/.test("ya") && !/(?<!x)a/.test("xa");
        }
    "#,
    );
    let mut live = Realm::new(Limits::default(), Default::default()).with_regexp(&RegExp);
    live.load(program).unwrap();
    check(&mut live, "run");
    let snapshot = live.snapshot().unwrap();
    let mut fork = Realm::fork(&snapshot).unwrap();
    let encoded = Realm::encode_snapshot(&snapshot);
    let mut restored = live
        .restore_in_session(&encoded, Limits::default(), None)
        .unwrap();
    for branch in [&mut live, &mut fork, &mut restored] {
        check(branch, "run");
    }
    let bytes = |r: &Realm| Realm::encode_snapshot(&r.snapshot().unwrap()).bytes;
    assert_eq!(bytes(&live), bytes(&fork));
    assert_eq!(bytes(&live), bytes(&restored));
}

#[test]
fn seeded_scoped_modifiers_restore_outer_flags() {
    let (_, program) = compile(
        r#"
        export function run() {
            const re = /^(?is-:a.)(?-i:[a-z])+B$/i;
            if (!re.test("A\nxB") || re.test("A\nXB") || re.flags !== "i") return false;
            if (!/a\n(?m:^b$)\n(?-s:.)/s.test("a\nb\nx")) return false;
            try { new RegExp("(?i-i:a)"); } catch (e) { return e instanceof SyntaxError; }
            return false;
        }
    "#,
    );
    let mut realm = Realm::new(Limits::default(), Default::default()).with_regexp(&RegExp);
    realm.load(program).unwrap();
    check(&mut realm, "run");
}

#[test]
fn seeded_unicode_properties_use_exact_names_and_fold_complements() {
    let (units, program) = compile(
        r#"
        export function run() {
            if (!/^\p{scx=Hira}$/u.test("ー") || /^\p{Script=Hiragana}$/u.test("ー"))
                return false;
            if (!/^[\p{Letter}\p{Nd}]+$/u.test("α中3") || /\p{Alphabetic}/u.test("3"))
                return false;
            if (!/\P{Lowercase_Letter}/iu.test("a") || !/\p{ASCII}/u.test("x"))
                return false;
            try { new RegExp("\\p{letter}", "u"); }
            catch (e) { return e instanceof SyntaxError; }
            return false;
        }
    "#,
    );
    assert_ne!(units & BuiltinUnit::RegExpProperties as u32, 0);
    let (plain, _) =
        compile("export function f(){return /a/u.test('a') || new RegExp('b', 'u').test('b')}");
    assert_eq!(plain & BuiltinUnit::RegExpProperties as u32, 0);
    let mut bare = Realm::new(Limits::default(), Default::default()).with_regexp(&RegExp);
    let before = Realm::encode_snapshot(&bare.snapshot().unwrap());
    assert!(
        matches!(bare.load(program.clone()), Err(Failure::Refused(e))
        if e.code == "builtin.unlinked" && e.message == "RegExpProperties")
    );
    assert_eq!(
        before.bytes,
        Realm::encode_snapshot(&bare.snapshot().unwrap()).bytes
    );
    let mut realm =
        Realm::new(Limits::default(), Default::default()).with_regexp(&REGEXP_WITH_PROPERTIES);
    realm.load(program).unwrap();
    check(&mut realm, "run");
}

#[test]
fn seeded_unlinked_core_and_unsupported_unicode_sets_are_distinct() {
    let (units, program) =
        compile("export function run(){return 'abc'.replace('b', 'x') === 'axc'}");
    assert_eq!(
        units & (BuiltinUnit::RegExp as u32 | BuiltinUnit::RegExpProperties as u32),
        0
    );
    let mut bare = Realm::new(Limits::default(), Default::default());
    bare.load(program).unwrap();
    check(&mut bare, "run");

    let (_, program) = compile("export function run(){return /[a&&a]/v.test('a')}");
    let mut linked = Realm::new(Limits::default(), Default::default()).with_regexp(&RegExp);
    linked.load(program).unwrap();
    assert!(matches!(
        linked.start_call("run", &[], &[], &Shape::Bool, &mut Local),
        CallOutcome::Settled(Err(Failure::Refused(e))) if e.code == "regexp.unicode-sets"
    ));
}
