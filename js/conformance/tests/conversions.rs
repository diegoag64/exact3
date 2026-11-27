#![forbid(unsafe_code)]
//! Every built-in parameter that takes a string, a number, an integer index or
//! count, a length or a property key, called with each argument form: the
//! primitive, the boxed primitive, an object with `valueOf`, with `toString`,
//! with `Symbol.toPrimitive`, a Symbol and a BigInt. Each call must answer what
//! the same call answers when the parameter's abstract operation (ECMA-262
//! §7.1) is applied to the argument first, and must convert its arguments in
//! the specification's order.
use exact_js_compile::compile_artifact;
use exact_js_syntax::{parse, Mode};
use exact_js_typed_arrays::TypedArrays;
use exact_js_value::Shape;
use exact_js_vm::{verify_with_units, Realm};
use exact_js_vm_api::*;

struct Local;
impl Host for Local {
    fn post(&mut self, _: RequestId, _: u32, _: Vec<HostArg>) {
        panic!("unexpected host operation")
    }

    fn call_sync(&mut self, op: u32, _: Vec<HostArg>) -> Result<HostValue, String> {
        panic!("unexpected synchronous host operation {op}")
    }
}

/// The abstract operation a parameter applies.
#[derive(Clone, Copy, Debug)]
enum Param {
    /// ToString.
    Str,
    /// ToNumber.
    Num,
    /// ToIntegerOrInfinity.
    Int,
    /// ToLength.
    Len,
    /// ToPropertyKey.
    Key,
}

impl Param {
    /// The reference conversion, written with the language's own operators.
    fn reference(self) -> &'static str {
        match self {
            Param::Str => "x => `${x}`",
            Param::Num => "x => +x",
            Param::Int => "x => { const n = +x; return n !== n ? 0 : Math.trunc(n) }",
            Param::Len => "x => { const n = +x; return n !== n || n <= 0 ? 0 : Math.min(Math.trunc(n), 2 ** 53 - 1) }",
            Param::Key => "x => Reflect.ownKeys({[x]: 0})[0]",
        }
    }

    /// The primitive every form of this parameter wraps.
    fn base(self) -> &'static str {
        match self {
            Param::Str => "'l'",
            Param::Num => "2.5",
            Param::Int | Param::Len => "2",
            Param::Key => "'length'",
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Form {
    Primitive,
    Boxed,
    ValueOf,
    ToString,
    ToPrimitive,
    Symbol,
    BigInt,
}

const FORMS: [Form; Form::BigInt as usize + 1] = [
    Form::Primitive,
    Form::Boxed,
    Form::ValueOf,
    Form::ToString,
    Form::ToPrimitive,
    Form::Symbol,
    Form::BigInt,
];

impl Form {
    /// An expression for this form of `base`; `tag` names it in the conversion log.
    fn make(self, base: &str, tag: char) -> String {
        match self {
            Form::Primitive => base.to_owned(),
            Form::Boxed => format!("Object({base})"),
            Form::ValueOf => format!(
                "{{valueOf() {{ log.push('{tag}'); return {base} }}, toString() {{ log.push('{tag}'); return String({base}) }}}}"
            ),
            Form::ToString => format!("{{toString() {{ log.push('{tag}'); return {base} }}}}"),
            Form::ToPrimitive => {
                format!("{{[Symbol.toPrimitive](h) {{ log.push('{tag}'); return {base} }}}}")
            }
            Form::Symbol => "Symbol('s')".to_owned(),
            Form::BigInt => "2n".to_owned(),
        }
    }
}

/// A call with parameters `@0`, `@1`, the operation each applies, and the
/// order in which the specification converts them.
const ROWS: &[(&str, &[Param], &str)] = &[
    ("'hello'.charAt(@0)", &[Param::Int], "a"),
    ("'hello'.charCodeAt(@0)", &[Param::Int], "a"),
    ("'hello'.codePointAt(@0)", &[Param::Int], "a"),
    ("'hello'.at(@0)", &[Param::Int], "a"),
    ("'hello'.slice(@0, @1)", &[Param::Int, Param::Int], "ab"),
    ("'hello'.substring(@0, @1)", &[Param::Int, Param::Int], "ab"),
    ("'hello'.indexOf(@0, @1)", &[Param::Str, Param::Int], "ab"),
    (
        "'hello'.lastIndexOf(@0, @1)",
        &[Param::Str, Param::Num],
        "ab",
    ),
    ("'hello'.includes(@0, @1)", &[Param::Str, Param::Int], "ab"),
    (
        "'hello'.startsWith(@0, @1)",
        &[Param::Str, Param::Int],
        "ab",
    ),
    ("'hello'.endsWith(@0, @1)", &[Param::Str, Param::Int], "ab"),
    ("'hello'.padStart(8, @0)", &[Param::Str], "a"),
    ("'hello'.padEnd(@0)", &[Param::Len], "a"),
    ("'hello'.padStart(@0, @1)", &[Param::Len, Param::Str], "a"),
    ("'hello'.repeat(@0)", &[Param::Int], "a"),
    ("'hello'.concat(@0, @1)", &[Param::Str, Param::Str], "ab"),
    ("'hello'.localeCompare(@0)", &[Param::Str], "a"),
    ("'hello'.split(@0)", &[Param::Str], "a"),
    (
        "String.fromCharCode(@0, @1)",
        &[Param::Num, Param::Num],
        "ab",
    ),
    ("['x', 'y', 'z'].join(@0)", &[Param::Str], "a"),
    ("['x', 'y', 'z'].indexOf('z', @0)", &[Param::Int], "a"),
    ("['x', 'y', 'z'].lastIndexOf('x', @0)", &[Param::Int], "a"),
    ("['x', 'y', 'z'].includes('x', @0)", &[Param::Int], "a"),
    (
        "['x', 'y', 'z'].slice(@0, @1)",
        &[Param::Int, Param::Int],
        "ab",
    ),
    (
        "['x', 'y', 'z', 'w'].splice(@0, @1)",
        &[Param::Int, Param::Int],
        "ab",
    ),
    (
        "['x', 'y', 'z', 'w'].fill(0, @0, @1)",
        &[Param::Int, Param::Int],
        "ab",
    ),
    (
        "['x', 'y', 'z', 'w'].copyWithin(@0, @1)",
        &[Param::Int, Param::Int],
        "ab",
    ),
    ("['x', 'y', 'z'].at(@0)", &[Param::Int], "a"),
    ("['x', 'y', 'z'].with(@0, 'q')", &[Param::Int], "a"),
    ("[[[1]], [2]].flat(@0)", &[Param::Int], "a"),
    (
        "['x', 'y', 'z'].toSpliced(@0, @1)",
        &[Param::Int, Param::Int],
        "ab",
    ),
    ("(1.25).toFixed(@0)", &[Param::Int], "a"),
    ("(255).toString(@0 * 8)", &[Param::Num], "a"),
    ("Math.max(@0, @1)", &[Param::Num, Param::Num], "ab"),
    ("Math.min(@0, @1)", &[Param::Num, Param::Num], "ab"),
    ("Math.pow(@0, @1)", &[Param::Num, Param::Num], "ab"),
    ("Math.floor(@0)", &[Param::Num], "a"),
    ("Math.abs(@0)", &[Param::Num], "a"),
    ("parseInt(@0, @1)", &[Param::Str, Param::Int], "ab"),
    ("parseFloat(@0)", &[Param::Str], "a"),
    ("isNaN(@0)", &[Param::Num], "a"),
    ("isFinite(@0)", &[Param::Num], "a"),
    ("({length: 1}).hasOwnProperty(@0)", &[Param::Key], "a"),
    ("Object.hasOwn({length: 1}, @0)", &[Param::Key], "a"),
    ("({length: 1}).propertyIsEnumerable(@0)", &[Param::Key], "a"),
    (
        "Object.getOwnPropertyDescriptor({length: 1}, @0)",
        &[Param::Key],
        "a",
    ),
    ("Reflect.get({length: 1}, @0)", &[Param::Key], "a"),
    ("Reflect.has({length: 1}, @0)", &[Param::Key], "a"),
    ("({length: 1})[@0]", &[Param::Key], "a"),
    ("@0 in {length: 1}", &[Param::Key], "a"),
    (
        "new Date(0).setUTCHours(@0, @1)",
        &[Param::Num, Param::Num],
        "ab",
    ),
    (
        "(function (a, b) { return [a, b] }).apply(null, {length: @0, 0: 'p', 1: 'q'})",
        &[Param::Len],
        "a",
    ),
];

fn module(row: usize) -> String {
    let (call, params, order) = ROWS[row];
    let mut cases = String::new();
    for form in FORMS {
        let mut actual = call.to_owned();
        let mut converted = call.to_owned();
        let mut setup = String::new();
        let mut values = String::new();
        for (i, param) in params.iter().enumerate() {
            let tag = (b'a' + i as u8) as char;
            let value = form.make(param.base(), tag);
            values += &format!("const v{i} = {value};\n");
            setup += &format!(
                "const v{i} = {value}; const c{i} = ({})(v{i});\n",
                param.reference()
            );
            actual = actual.replace(&format!("@{i}"), &format!("v{i}"));
            converted = converted.replace(&format!("@{i}"), &format!("c{i}"));
        }
        cases += &format!(
            "{{ const form = {form:?};
               let want, got, order;
               try {{ {setup} want = ser(() => {converted}) }} catch (e) {{ want = 'throw:' + e.name }}
               log.length = 0;
               try {{ {values} got = ser(() => {actual}); order = log.join('') }} catch (e) {{ got = 'throw:' + e.name; order = log.join('') }}
               if (got !== want) out.push(form + ': got ' + got + ', want ' + want);
               if (typeof want === 'string' && !want.startsWith('throw') && log.length && order !== {order:?}.slice(0, order.length))
                   out.push(form + ': converted in order ' + order + ', want ' + {order:?});
               count++; }}\n",
            form = format!("{form:?}"),
        );
    }
    format!(
        "const log = [];
         function ser(f) {{
             const v = f();
             if (typeof v === 'symbol') return 'symbol';
             if (typeof v === 'bigint') return v + 'n';
             if (v === undefined) return 'undefined';
             try {{ return JSON.stringify(v) }} catch (e) {{ return String(v) }}
         }}
         let count = 0;
         export function main() {{ const out = []; {cases} return count + '|' + out.join('\\n') }}"
    )
}

fn run(row: usize) -> Result<(usize, String), String> {
    let source = module(row);
    let m = parse(&source, Mode::Module, &Default::default()).map_err(|e| format!("{e:?}"))?;
    let artifact = compile_artifact(&m).map_err(|e| format!("{e:?}"))?;
    let program = verify_with_units(&artifact.encode(), artifact.required_units)
        .map_err(|e| format!("{e:?}"))?;
    let mut realm = Realm::with_builtins(Limits::default(), Default::default(), &TypedArrays)
        .with_regexp(&exact_js_regexp::RegExp)
        .with_bigint_provider(&exact_js_bigint::BigInts);
    realm.load(program).map_err(|e| format!("{e:?}"))?;
    match realm.start_call("main", &[], &[], &Shape::String, &mut Local) {
        CallOutcome::Settled(Ok(value)) => {
            let text = value.text().to_owned();
            let (count, rest) = text.split_once('|').ok_or("no count")?;
            Ok((count.parse().map_err(|_| "count")?, rest.to_owned()))
        }
        other => Err(format!("{other:?}")),
    }
}

#[test]
fn every_conversion_parameter_converts_each_form_in_order() {
    let mut failures = Vec::new();
    let mut compared = 0;
    for (row, (call, ..)) in ROWS.iter().enumerate() {
        match run(row) {
            Ok((count, mismatches)) => {
                compared += count;
                for line in mismatches.lines() {
                    failures.push(format!("{call}: {line}"));
                }
            }
            Err(error) => failures.push(format!("{call}: {error}")),
        }
    }
    println!("compared {compared} calls");
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert_eq!(compared, ROWS.len() * FORMS.len());
}

#[test]
fn seeded_a_parameter_read_without_conversion_is_refused() {
    // A call that reads its argument as a number without ToPrimitive answers
    // differently from the converted call for an object argument.
    let anchor = "'hello'.charAt(@0)";
    assert_eq!(ROWS.iter().filter(|r| r.0 == anchor).count(), 1);
    let row = ROWS.iter().position(|r| r.0 == anchor).unwrap();
    let source = module(row).replacen(
        "got = ser(() => 'hello'.charAt(v0))",
        "got = ser(() => 'hello'.charAt(typeof v0 === 'object' ? 0 : v0))",
        FORMS.len(),
    );
    assert_ne!(source, module(row));
    let m = parse(&source, Mode::Module, &Default::default()).unwrap();
    let artifact = compile_artifact(&m).unwrap();
    let program = verify_with_units(&artifact.encode(), artifact.required_units).unwrap();
    let mut realm = Realm::new(Limits::default(), Default::default())
        .with_bigint_provider(&exact_js_bigint::BigInts);
    realm.load(program).unwrap();
    let CallOutcome::Settled(Ok(value)) =
        realm.start_call("main", &[], &[], &Shape::String, &mut Local)
    else {
        panic!("main did not settle")
    };
    assert!(value.text().contains("ValueOf: got"), "{}", value.text());
}

#[test]
fn seeded_a_data_view_setter_converts_its_value_before_the_bounds_check() {
    use exact_js_bigint::{BigIntTypedArrays, BigInts};
    let source = "
        export function run() {
            const view = new DataView(new ArrayBuffer(8));
            const log = [];
            const value = (v) => ({ valueOf() { log.push('value'); return v; } });
            const calls = [
                () => view.setFloat16(2 ** 32, value(1)),
                () => view.setFloat64(2 ** 32, value(1)),
                () => view.setUint8(2 ** 32, value(1)),
                () => view.setBigInt64(2 ** 32, value(1n)),
            ];
            for (const call of calls) {
                try { call(); } catch (e) { log.push(e instanceof RangeError ? 'range' : 'other'); }
            }
            try { view.setFloat32(2 ** 53, value(1)); } catch (e) { log.push(e instanceof RangeError ? 'range' : 'other'); }
            try { view.setInt16(2 ** 32, { valueOf() { throw 'mine'; } }); } catch (e) { log.push(e); }
            try { view.getInt8(2 ** 32); } catch (e) { log.push(e instanceof RangeError ? 'range' : 'other'); }
            return log.join();
        }
    ";
    let module = parse(source, Mode::Module, &Default::default()).unwrap();
    let artifact = compile_artifact(&module).unwrap();
    let code = verify_with_units(&artifact.encode(), artifact.required_units).unwrap();
    let mut realm =
        Realm::with_builtins(Default::default(), Default::default(), &BigIntTypedArrays)
            .with_bigint_provider(&BigInts);
    realm.load(code).unwrap();
    assert_eq!(
        realm.start_call("run", &[], &[], &Shape::String, &mut Local),
        CallOutcome::Settled(Ok(Value::str(
            "value,range,value,range,value,range,value,range,range,mine,range"
        )))
    );
}
