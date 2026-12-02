//! The type print a request's key covers: a parameter's and the answer's type at every depth
//! the build admits, with each list's declared maximum, each type row written once.
//!
//! Its cost law (LLP 1177.010 W10). Workload: `n`, the length of a chain of record types `T1`
//! to `Tn`, each with two fields of the one before, under a parameter `option<Tn>`. Counted
//! work: the values the print writes for the parameter's type. Bound: at most six for each type
//! row and each field row of the plan, however many paths through the chain reach a row (there
//! are 2^n).
use super::*;
use exact_plan::TypesId;

/// What a print gives for a type, or `None` when it gives no key.
type Print = fn(&Plan, TypesId) -> Option<Vec<Value>>;

fn print(plan: &Plan, ty: TypesId) -> Option<Vec<Value>> {
    let mut out = Vec::new();
    type_print(plan, ty, &mut vec![0; plan.types.len()], &mut out)?;
    Some(out)
}

/// The seed: a kept record's signature, which reads 32 levels and writes a type at each path
/// that reaches it.
fn signature(plan: &Plan, ty: TypesId) -> Option<Vec<Value>> {
    match crate::surface_record::keep_signature(plan, ty)? {
        Value::List(list) => Some(list.to_vec()),
        _ => None,
    }
}

/// Each answer depth, in lists of `string` under a record, that `print` gives no key for.
fn unprinted_depths(print: Print) -> Vec<usize> {
    let mut missed = Vec::new();
    for lists in [33, 63] {
        let plan = contract::compile(&format!(
            r#"shape Answer
  title: string
  deep: string{}

source item() as shape Answer
  url "https://items.example/items"

component App
  resource answer = item() as shape Answer keep
  view
    text answer.title
"#,
            "[]".repeat(lists)
        ))
        .unwrap();
        if print(&plan, plan.resources[0].ty).is_none() {
            missed.push(lists);
        }
    }
    missed
}

#[test]
fn an_answer_is_printed_at_every_depth_the_build_admits() {
    assert_eq!(unprinted_depths(print), Vec::<usize>::new());
}

#[test]
fn the_depth_check_refuses_a_print_that_reads_32_levels() {
    assert_eq!(unprinted_depths(signature), [33, 63]);
}

/// A plan whose request's one parameter is `option<T{n}>`.
fn chain(n: usize) -> Plan {
    let mut source = String::from("shape T0\n  v: number\n\n");
    for k in 1..=n {
        source += &format!("shape T{k}\n  a: T{}\n  b: T{}\n\n", k - 1, k - 1);
    }
    source += &format!(
        r#"shape Answer
  title: string

source item(t: option<T{n}>) as shape Answer
  url "https://items.example/items"
  method "POST"
  body json

component App
  state t: option<T{n}> = none
  resource answer = item(t) as shape Answer
  view
    text answer.title
"#
    );
    contract::compile(&source).unwrap()
}

/// Each chain length of `sizes` whose print is over its bound: the length, the values written
/// and the bound.
fn over_bound(print: Print, sizes: &[usize]) -> Vec<(usize, Option<usize>, usize)> {
    let mut over = Vec::new();
    for &n in sizes {
        let plan = chain(n);
        let fetch = plan.fetch_named("item").expect("the declared source");
        let params = &plan.sources[fetch.source.0 as usize].params;
        let ty = plan.source_params[params.iter().next().unwrap().0 as usize].ty;
        let bound = 6 * (plan.types.len() + plan.fields.len());
        let written = print(&plan, ty).map(|out| out.len());
        println!("chain of {n}: {written:?} values written, bound {bound}");
        if written.is_none_or(|w| w > bound) {
            over.push((n, written, bound));
        }
    }
    over
}

#[test]
fn a_type_print_grows_with_the_type_rows_not_the_paths_through_them() {
    assert_eq!(over_bound(print, &[2, 16, 20]), []);
}

/// The seed at 2 and 16 (at 20 it writes 15,728,638 values).
#[test]
fn the_print_law_refuses_a_print_that_writes_each_path() {
    let over = over_bound(signature, &[2, 16]);
    assert_eq!(
        over.iter().map(|o| o.0).collect::<Vec<_>>(),
        [16],
        "{over:?}"
    );
}

/// Whether `print` tells `number[2]` from `number[3]`, as a parameter's type and as the
/// answer's field: each place where it does not.
fn unprinted_maxima(print: Print) -> Vec<&'static str> {
    let plan = |max: usize| {
        contract::compile(&format!(
            r#"shape Answer
  title: string
  tags: number[{max}]

source item(n: number[{max}]) as shape Answer
  url "https://items.example/items"
  method "POST"
  body json

component App
  resource answer = item([1]) as shape Answer keep
  view
    text answer.title
"#
        ))
        .unwrap()
    };
    let (two, three) = (plan(2), plan(3));
    let param = |plan: &Plan| {
        let fetch = plan.fetch_named("item").unwrap();
        let p = plan.sources[fetch.source.0 as usize].params.iter().next();
        print(plan, plan.source_params[p.unwrap().0 as usize].ty)
    };
    let answer = |plan: &Plan| print(plan, plan.resources[0].ty);
    let mut missed = Vec::new();
    if param(&two) == param(&three) {
        missed.push("parameter");
    }
    if answer(&two) == answer(&three) {
        missed.push("answer");
    }
    missed
}

#[test]
fn a_print_tells_a_lists_declared_maximum() {
    assert_eq!(unprinted_maxima(print), Vec::<&str>::new());
}

/// Seed: the print of a plan whose list maxima are dropped.
#[test]
fn the_maximum_check_refuses_a_print_without_maxima() {
    let unbounded: Print = |plan, ty| {
        let mut plan = plan.clone();
        plan.list_maxima.clear();
        print(&plan, ty)
    };
    assert_eq!(unprinted_maxima(unbounded), ["parameter", "answer"]);
}
