#[path = "../lifecycle.rs"]
mod lifecycle;
mod support;
use exact_engine_wire::*;
use serde_json::{json, Value};
fn cases() -> Vec<Value> {
    serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/lifecycle.json"))).unwrap()
}
fn native(c: &Value) -> Value {
    let mut s = Reference::new(7);
    let g = s.start();
    let mut checks = 0;
    let mut ended = Vec::new();
    let op = c["operation"].as_str().unwrap();
    let mut f = Frame {
        envelope: Envelope {
            version: VERSION,
            session: 7,
            generation: g,
            correlation: 0,
        },
        message: Message::Reply {
            failure: Failure::None,
            detail: String::new(),
            payload: vec![],
        },
    };
    let a = if op == "zero" {
        if c["issued"] == true {
            s.issue(g, "a", 3, 0).unwrap();
        }
        0
    } else {
        let a = s.issue(g, "a", 3, 0).unwrap();
        f.envelope.correlation = a;
        if op != "restart" {
            s.issue(g, "b", 3, 0).unwrap();
        }
        a
    };
    let table: toml::Value = include_str!("../tables/call.toml").parse().unwrap();
    let code = |kind: &str, name: &str| {
        table["enum"][kind]
            .as_array()
            .unwrap()
            .iter()
            .position(|n| n.as_str() == Some(name))
            .unwrap() as u8
    };
    if op == "retire" {
        s.set_owner(
            a,
            Owner::decode(code("Owner", c["owner"].as_str().unwrap())).unwrap(),
        );
        s.set_suspended(c["suspended"].as_bool().unwrap());
        let failure = Failure::decode(code("Failure", c["failure"].as_str().unwrap())).unwrap();
        f.message = if c["event"] == "Control" {
            f.envelope.correlation = 0;
            Message::Control {
                failure,
                detail: String::new(),
            }
        } else {
            Message::Reply {
                failure,
                detail: String::new(),
                payload: vec![],
            }
        };
    }
    if op == "suspend" {
        s.set_suspended(true);
    }
    if op == "cancel" {
        s.set_owner(
            a,
            Owner::decode(code("Owner", c["owner"].as_str().unwrap())).unwrap(),
        );
        s.set_owner(a, Owner::Active);
    }
    let bytes = write(&f, &mut Work::default()).unwrap();
    if op == "duplicate" {
        s.receive(
            g,
            3,
            &bytes,
            |_, _| {
                checks += 1;
                true
            },
            &mut Work::default(),
        );
    }
    if op == "restart" {
        ended = s.retire(g, Failure::Retired);
        let next = s.start();
        let b = s.issue(next, "next", 3, 0).unwrap();
        assert!(next > g && b > a);
    }
    let (_, d, e) = s.receive(
        g,
        3,
        &bytes,
        |_, _| {
            checks += 1;
            if op == "throw" {
                panic!("checker failed");
            }
            true
        },
        &mut Work::default(),
    );
    ended.extend(e);
    let mut named: Vec<_> = ended.iter().map(|e| e.source.clone()).collect();
    named.sort();
    let mut out = json!({"verdict":d.verdict as u8,"spend":d.spend,"remaining":s.outstanding(),"checks":checks,"ended":ended.len(),"named":named});
    if op == "suspend" {
        s.set_suspended(false);
        out["resumed"] = json!(
            s.receive(g, 3, &bytes, |_, _| true, &mut Work::default())
                .1
                .verdict as u8
        );
    }
    if op == "restart" {
        out["monotonic"] = json!(true);
    }
    if op == "throw" {
        out["redelivery"] = json!(
            s.receive(
                g,
                3,
                &bytes,
                |_, _| panic!("spent checker"),
                &mut Work::default()
            )
            .1
            .verdict as u8
        );
    }
    out
}
fn accepts(got: &[Value], cases: &[Value]) -> bool {
    let table: toml::Value = include_str!("../tables/call.toml").parse().unwrap();
    got.len() == cases.len()
        && got.iter().zip(cases).all(|(g, c)| {
            let v = table["enum"]["Verdict"]
                .as_array()
                .unwrap()
                .iter()
                .position(|v| v.as_str() == c["verdict"].as_str())
                .unwrap();
            ["spend", "remaining", "checks", "ended"]
                .iter()
                .all(|k| g[k] == c[k])
                && g["verdict"] == v
                && (c["operation"] != "suspend" || g["resumed"] == Verdict::Accepted as u8)
                && (c["operation"] != "throw" || g["redelivery"] == Verdict::Consumed as u8)
                && (c["operation"] != "restart" || g["monotonic"] == true)
                && g["named"].as_array().is_some_and(|n| {
                    n.len() == c["ended"].as_u64().unwrap() as usize
                        && n.iter()
                            .map(|v| v.as_str().unwrap())
                            .collect::<std::collections::BTreeSet<_>>()
                            .len()
                            == n.len()
                })
        })
}
#[test]
fn generated_lifecycle_cases_run_both_readers_and_both_script_artifacts() {
    let cases = cases();
    assert_eq!(cases.len(), 75);
    let table: toml::Value = include_str!("../tables/call.toml").parse().unwrap();
    assert_eq!(cases, lifecycle::cases(&table));
    let rust_cases: Vec<_> = cases
        .iter()
        .filter(|c| c["script_only"] != true)
        .cloned()
        .collect();
    let got: Vec<_> = rust_cases.iter().map(native).collect();
    assert!(accepts(&got, &rust_cases), "{got:?}");
    let rows: Vec<_> = cases.iter().map(|c| json!({"lifecycleCase":c})).collect();
    let got = support::page("generated-lifecycle", &rows);
    assert!(accepts(&got, &cases), "{got:?}");
    eprintln!(
        "generated lifecycle cases={} accepted Rust, development script and production script",
        cases.len()
    );
}
#[test]
fn seeded_table_lifecycle_mutations_change_real_behavior() {
    let table: toml::Value = include_str!("../tables/call.toml").parse().unwrap();
    let (good_rs, good_js) = lifecycle::generate(&table);
    let source = include_str!(concat!(env!("OUT_DIR"), "/wire.rs"));
    let cases = cases();
    let rows: Vec<_> = cases.iter().map(|c| json!({"lifecycleCase":c})).collect();
    for (transition, action) in [
        ("spend", "erase-call"),
        ("cancel", "erase-cancelled"),
        ("suspend", "set-suspended"),
        ("retire", "close-generation"),
    ] {
        let mut seed = table.clone();
        seed["transition"][transition]["actions"]
            .as_array_mut()
            .unwrap()
            .retain(|a| a.as_str() != Some(action));
        let (rs, js) = lifecycle::generate(&seed);
        let seeded = support::replace_once(DEVELOPMENT_PAGE_MODULE, &good_js, &js);
        assert!(
            !accepts(
                &support::page_source(&format!("transition-{transition}"), &rows, &seeded),
                &cases
            ),
            "{transition} mutation escaped"
        );
        let seeded = support::replace_once(source, &good_rs, &rs);
        let check = r#"#[test] fn transitions() {let mut s=Reference::new(7);let g=s.start();let a=s.issue(g,"a",3,0).unwrap();let f=Frame{envelope:Envelope{version:VERSION,session:7,generation:g,correlation:a},message:Message::Reply{failure:Failure::None,detail:String::new(),payload:vec![]}};let b=write(&f,&mut Work::default()).unwrap();s.set_suspended(true);assert_eq!(s.receive(g,3,&b,|_,_|true,&mut Work::default()).1.verdict,Verdict::Suspended);s.set_suspended(false);s.receive(g,3,&b,|_,_|true,&mut Work::default());assert_eq!(s.outstanding(),0);let a=s.issue(g,"a",3,0).unwrap();s.set_owner(a,Owner::Inactive);assert_eq!(s.outstanding(),0);s.retire(g,Failure::Retired);assert_eq!(s.issue(g,"a",3,0),Err(Failure::Retired));}"#;
        assert!(!support::rust_source(
            &format!("transition-{transition}"),
            &seeded,
            check
        ));
    }
}

#[test]
fn seeded_checker_reservation_and_revalidation_are_required_by_generated_cases() {
    let cases: Vec<_> = cases()
        .into_iter()
        .filter(|c| c["operation"] == "checker")
        .collect();
    let rows: Vec<_> = cases.iter().map(|c| json!({"lifecycleCase":c})).collect();
    assert!(accepts(&support::page("checker-cases", &rows), &cases));
    for (anchor, replacement) in [
        ("entry.phase=Phase.Checking;", ""),
        (
            "decision=admitted(table,context,frame,true,work).decision;",
            "decision=valueDecision(typed);",
        ),
    ] {
        let seed = support::replace_once(DEVELOPMENT_PAGE_MODULE, anchor, replacement);
        assert!(!accepts(
            &support::page_source("checker-seed", &rows, &seed),
            &cases
        ));
    }
}

#[test]
fn seeded_production_retirement_restart_and_checker_drift_is_refused() {
    let cases = cases();
    let rows: Vec<_> = cases.iter().map(|c| json!({"lifecycleCase":c})).collect();
    assert!(support::page_pair(
        "production-lifecycle",
        &rows,
        DEVELOPMENT_PAGE_MODULE,
        PAGE_MODULE
    )
    .is_ok());
    for (anchor, replacement) in [
        ("if(entry.carrier_generation===generation)", "if(false)"),
        (
            "start() {",
            "start() {this.lastGeneration=0n;this.lastCorrelation=0n;",
        ),
        ("catch {}", "catch {typed=true;}"),
    ] {
        let seed = support::replace_once(PAGE_MODULE, anchor, replacement);
        let result = support::page_pair(
            "production-lifecycle-seed",
            &rows,
            DEVELOPMENT_PAGE_MODULE,
            &seed,
        );
        assert!(result.is_err(), "production mutation escaped");
        eprintln!("refused production seed: {}", result.unwrap_err());
    }
}
