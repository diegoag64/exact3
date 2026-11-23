#[path = "../../support/value.rs"]
mod support;
#[path = "../../src/wire.rs"]
mod wire;
use exact_plan::{Plan, Stdlib, Value, asm::Asm};
#[path = "../../src/benchmark.rs"]
mod benchmark;
mod resource;
use exact_route::{Entry, Route, Router, Tab, Table};
use exact_runner::vm::{self, Env, Strings};
use serde_json::Value as Json;
use std::io::{self, BufRead};
use support::*;
fn table() -> Table {
    Table {
        routes: [
            ("home", "/", None, true),
            ("detail", "/d", Some(0), false),
            ("leaf", "/d/l", Some(1), false),
            ("search", "/s", None, true),
            ("other", "/s/o", Some(3), false),
        ]
        .into_iter()
        .map(|(name, pattern, parent, tab)| Route {
            name: name.into(),
            pattern: pattern.into(),
            parent,
            tab,
            notfound: false,
        })
        .collect(),
    }
}
fn router_in(v: V) -> Router {
    let tab = if let V::Str(x) = nth(v.clone(), n(0.0)) {
        x
    } else {
        panic!("tab text required")
    };
    let tabs = items(nth(v.clone(), n(1.0)))
        .into_iter()
        .map(|t| Tab {
            name: match nth(t.clone(), n(0.0)) {
                V::Str(x) => x,
                _ => panic!("tab name required"),
            },
            stack: items(nth(t, n(1.0)))
                .into_iter()
                .map(|e| {
                    let text = |i| match nth(e.clone(), n(i)) {
                        V::Str(x) => x,
                        _ => panic!("entry text required"),
                    };
                    Entry {
                        id: number(nth(e.clone(), n(0.0))) as u64,
                        name: text(1.0),
                        url: text(2.0),
                        tab: text(3.0),
                        params: Default::default(),
                        fragment: text(5.0),
                    }
                })
                .collect(),
        })
        .collect();
    Router {
        tab,
        tabs,
        next: number(nth(v, n(2.0))) as u64,
    }
}
fn router_out(r: Router) -> V {
    a(vec![
        s(&r.tab),
        a(r.tabs
            .into_iter()
            .map(|t| {
                a(vec![
                    s(&t.name),
                    a(t.stack
                        .into_iter()
                        .map(|e| {
                            a(vec![
                                n(e.id as f64),
                                s(&e.name),
                                s(&e.url),
                                s(&e.tab),
                                a(vec![]),
                                s(&e.fragment),
                            ])
                        })
                        .collect()),
                ])
            })
            .collect()),
        n(r.next as f64),
    ])
}
fn value_in(x: V) -> Value {
    match x {
        V::Num(x) => Value::Number(x),
        V::Str(x) => Value::str(&x),
        V::Bool(x) => Value::Bool(x),
        V::Arr(xs) => Value::list(xs.into_iter().map(value_in).collect()),
        V::Nil => Value::Option(None),
    }
}
fn value_out(x: Value) -> V {
    match x {
        Value::Number(x) => n(x),
        Value::Bool(x) => b(x),
        Value::List(xs) => a(xs.iter().cloned().map(value_out).collect()),
        Value::Option(None) => a(vec![s("none")]),
        Value::Option(Some(x)) => a(vec![s("some"), value_out((*x).clone())]),
        x if x.is_str() => s(x.as_str().unwrap()),
        _ => panic!("unsupported oracle value; extend the adapter"),
    }
}
fn range(x: f64) -> V {
    let plan = Plan::default();
    let strings = Strings::new(&plan);
    let env = Env {
        demand: None,
        plan: &plan,
        strings: &strings,
        router: None,
        lists: None,
        format: None,
        geometry: None,
        slots: &[],
        derives: &[],
        resources: (&[][..]).into(),
        params: &[],
        frames: &[],
        now_ms: 0.0,
        pending_resources: (&[][..]).into(),
        current_resources: (&[][..]).into(),
        failed_resources: (&[][..]).into(),
        failed_why: (&[][..]).into(),
        pending_mutations: &[],
        failed_mutations: &[],
        store_dependent_derives: &[],
        store_dependent_resources: (&[][..]).into(),
    };
    let mut code = Asm::new();
    code.number(x).call(Stdlib::Range);
    match vm::eval(&code.finish(), &env, &[]) {
        Ok(out) => value_out(out.value),
        Err(vm::Trap::RangeCount { .. }) => a(vec![s("error"), s("range-count")]),
        Err(vm::Trap::IterationLimit { .. }) => a(vec![s("outside"), s("list-bound")]),
        Err(e) => panic!("range oracle failed: {e:?}; fix the adapter"),
    }
}
fn main() {
    for line in io::stdin().lock().lines() {
        let input: Json = serde_json::from_str(&line.unwrap()).unwrap();
        let name = input["fn"].as_str().unwrap();
        let args: Vec<V> = input["args"]
            .as_array()
            .unwrap()
            .iter()
            .map(wire::decode)
            .collect();
        let eval = || {
            let args = args.clone();
            let x = |i: usize| args[i].clone();
            match name {
                "resolve" => {
                    let location = match x(0) {
                        V::Str(x) => x,
                        _ => panic!("location required"),
                    };
                    let t = table();
                    let chain = t.chain(&location);
                    let frag = exact_route::fragment_of(&location);
                    let ds: Vec<V> = chain
                        .into_iter()
                        .map(|d| a(vec![s(&d.name), s(&d.url), s(&d.tab), a(vec![]), s(&frag)]))
                        .collect();
                    let leaf = ds.last().cloned().unwrap_or(V::Nil);
                    let roots = a(t
                        .routes
                        .iter()
                        .filter(|r| r.tab)
                        .map(|r| {
                            a(vec![
                                s(&r.name),
                                s(&r.pattern),
                                s(&r.name),
                                a(vec![]),
                                s(""),
                            ])
                        })
                        .collect());
                    a(vec![leaf, a(ds), roots])
                }
                "router" => {
                    let r = router_in(x(0));
                    let verb = match x(1) {
                        V::Str(x) => x,
                        _ => panic!("verb required"),
                    };
                    let location = input["location"].as_str().unwrap();
                    let t = table();
                    let (r, _) = match verb.as_str() {
                        "open" => exact_route::open(&t, r, location),
                        "push" => exact_route::push(&t, r, location),
                        "replace" => exact_route::replace(&t, r, location),
                        "back" => exact_route::back(&t, r),
                        "select" => exact_route::select(&t, r, location),
                        "go" => exact_route::go(&t, r, location),
                        _ => panic!("declared verb required"),
                    };
                    router_out(r)
                }
                "refusing" => range(number(x(0))),
                "resource" => resource::step(args),
                _ => {
                    let f = match name {
                        "numeric" => Stdlib::Floor,
                        "text_len" => Stdlib::Length,
                        "collection" => Stdlib::First,
                        "formatting" => Stdlib::FormatTime,
                        _ => panic!("declared function required"),
                    };
                    let mut vs: Vec<Value> = args.into_iter().map(value_in).collect();
                    if name == "formatting" {
                        let two = matches!(vs.pop(), Some(Value::Bool(true)));
                        vs.push(Value::str(if two { "2-digit" } else { "short" }));
                        vs.push(Value::str(""));
                    }
                    value_out(
                        exact_runner::stdlib::call(f, &vs, 0.0, &Plan::default(), None, None, None)
                            .unwrap(),
                    )
                }
            }
        };
        if let Some(iterations) = input["iterations"].as_u64() {
            println!("{}", benchmark::run(iterations, eval));
        } else {
            println!("{}", wire::encode(eval()));
        }
    }
}
