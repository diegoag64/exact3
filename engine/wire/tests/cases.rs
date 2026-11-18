#[path = "../policy.rs"]
#[allow(dead_code)]
mod policy;
mod support;
use exact_engine_wire::*;
use serde_json::{json, Value};

use support::fixtures::{corrupt, fixture, flag};
#[test]
fn adverse_cases_match_both_languages() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/cases.json"))).unwrap();
    assert!(cases.iter().filter(|c| flag(c, "pair")).count() >= 200);
    eprintln!(
        "adverse cases={} pairs={}",
        cases.len(),
        cases.iter().filter(|c| flag(c, "pair")).count()
    );
    let schema: toml::Value = include_str!("../tables/call.toml").parse().unwrap();
    let verdicts = schema["enum"]["Verdict"].as_array().unwrap();
    let mut rows = vec![];
    for case in &cases {
        let (frame, c, entries) = fixture(case);
        let mut work = Work::default();
        let mut bytes = write(&frame, &mut work).unwrap();
        corrupt(&mut bytes, case);
        let typed = match &frame.message {
            Message::Reply { payload, .. } => exact_plan::Value::from_bytes(payload)
                .ok()
                .is_some_and(|v| v.as_str().is_some()),
            _ => true,
        };
        assert_eq!(
            typed,
            case.get("typed").and_then(Value::as_bool).unwrap_or(true)
        );

        let (decoded, decision) = receive(
            &mut Table { entries: &entries },
            c,
            &bytes,
            |_, _| typed,
            &mut work,
        );
        if let Some(m) = decoded {
            assert_eq!(write(&m, &mut Work::default()).unwrap(), bytes);
        }
        let (verdict, spend) = (format!("{:?}", decision.verdict), decision.spend);
        assert_eq!(
            verdict, case["verdict"],
            "{} {}",
            case["name"], case["rule"]
        );
        assert_eq!(spend, case["spend"], "{}", case["name"]);
        let entries:Vec<_>=entries.iter().map(|(k,e)|json!([k.to_string(),{"session":e.session.to_string(),"generation":e.generation.to_string(),"carrier_generation":e.carrier_generation.to_string(),"owner":e.owner as u8,"phase":e.phase as u8}])).collect();
        rows.push(json!({"bytes":bytes,"typed":typed,"context":{"session":c.session.to_string(),"generation":c.generation.to_string(),"carrier_generation":c.carrier_generation.to_string(),"suspended":c.suspended,"highest_correlation":c.highest_correlation.to_string(),"retired_generation":c.retired_generation.to_string()},"entries":entries}));
    }
    let got = support::page("cases", &rows);
    assert_eq!(got.len(), cases.len());
    for ((case, row), got) in cases.iter().zip(&rows).zip(&got) {
        let verdict = if let Some(error) = got.get("error") {
            format!(
                "{:?}",
                Failure::decode(error.as_u64().unwrap() as u8).unwrap()
            )
        } else {
            if got.get("rejected").is_none() {
                assert_eq!(got["bytes"], row["bytes"], "{}", case["name"]);
            }
            assert_eq!(got["decision"]["spend"], case["spend"]);
            let expects_check = usize::from(case["spend"] == true && case.get("failure").is_none());
            assert_eq!(
                got["decision"]["checks"], expects_check,
                "{} checked a refused value",
                case["name"]
            );
            verdicts[got["decision"]["verdict"].as_u64().unwrap() as usize]
                .as_str()
                .unwrap()
                .to_string()
        };
        assert_eq!(
            verdict, case["verdict"],
            "{} {}",
            case["name"], case["rule"]
        );
        eprintln!(
            "{} => {} spent={} ({})",
            case["name"], verdict, case["spend"], case["rule"]
        );
    }
}
#[test]
fn refusal_and_spending_are_distinct_and_reference_is_pure() {
    let (frame, c, mut entries) = fixture(&json!({"typed":false}));
    let first = matching(&mut Table { entries: &entries }, c, &frame, false);
    assert_eq!(
        first,
        Decision {
            verdict: Verdict::CommitRefused,
            spend: true
        }
    );
    assert_eq!(entries[&11].phase, Phase::Live);
    entries.get_mut(&11).unwrap().phase = Phase::Spent;
    let duplicate = matching(&mut Table { entries: &entries }, c, &frame, false);
    assert_eq!(
        duplicate,
        Decision {
            verdict: Verdict::Consumed,
            spend: false
        }
    );
}
#[test]
fn seeded_matcher_rule_changes_are_refused_by_the_adverse_verdicts() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/cases.json"))).unwrap();
    let schema: toml::Value = include_str!("../tables/call.toml").parse().unwrap();
    let mut rows = vec![];
    for case in &cases {
        let (m, c, entries) = fixture(case);
        let mut bytes = write(&m, &mut Work::default()).unwrap();
        corrupt(&mut bytes, case);
        let entries:Vec<_>=entries.iter().map(|(k,e)|json!([k.to_string(),{"session":e.session.to_string(),"generation":e.generation.to_string(),"carrier_generation":e.carrier_generation.to_string(),"owner":e.owner as u8,"phase":e.phase as u8}])).collect();
        rows.push(json!({"direct":true,"bytes":bytes,"typed":case.get("typed").and_then(Value::as_bool).unwrap_or(true),"context":{"session":c.session.to_string(),"generation":c.generation.to_string(),"carrier_generation":c.carrier_generation.to_string(),"suspended":c.suspended,"highest_correlation":c.highest_correlation.to_string(),"retired_generation":c.retired_generation.to_string()},"entries":entries}));
    }
    let verdicts = schema["enum"]["Verdict"].as_array().unwrap();
    let check = |results: &[Value]| {
        results.iter().zip(&cases).all(|(got, case)| {
            if let Some(failure) = got.get("error") {
                format!(
                    "{:?}",
                    Failure::decode(failure.as_u64().unwrap() as u8).unwrap()
                ) == case["verdict"]
            } else {
                verdicts[got["decision"]["verdict"].as_u64().unwrap() as usize]
                    .as_str()
                    .unwrap()
                    == case["verdict"]
                    && got["decision"]["spend"] == case["spend"]
            }
        })
    };
    let good = DEVELOPMENT_PAGE_MODULE;
    assert!(check(&support::page_source("rules-good", &rows, good)));
    for rule in schema["match"].as_array().unwrap() {
        let condition = policy::emit(&schema, &rule["test"], true);
        let verdict = rule["verdict"].as_str().unwrap();
        let spend = rule
            .get("spend")
            .and_then(toml::Value::as_bool)
            .unwrap_or(false);
        let anchor =
            format!("if ({condition}) return {{decision:{{verdict:Verdict.{verdict},spend:{spend}}},entry}};");
        let wrong = if verdict == "Accepted" {
            "WrongSession"
        } else {
            "Accepted"
        };
        let seed = support::replace_once(
            good,
            &anchor,
            &format!("if ({condition}) return {{decision:{{verdict:Verdict.{wrong},spend:{spend}}},entry}};"),
        );
        let name = format!("rule-seed-{}", rule["when"].as_str().unwrap());
        assert!(
            !check(&support::page_source(&name, &rows, &seed)),
            "{} escaped",
            rule["rule"]
        );
    }
}

#[test]
fn owner_transition_cancels_before_reactivation() {
    for owner in [Owner::Inactive, Owner::Gone] {
        let (frame, c, mut entries) = fixture(&json!({}));
        assert!(entries.get_mut(&11).unwrap().set_owner(owner));
        let first = matching(&mut Table { entries: &entries }, c, &frame, true);
        assert_eq!(first.verdict, Verdict::Cancelled);
        entries.get_mut(&11).unwrap().set_owner(Owner::Active);
        let again = matching(&mut Table { entries: &entries }, c, &frame, true);
        assert_eq!(again.verdict, Verdict::Cancelled);
        assert!(!again.spend);
    }
}

#[test]
fn seeded_owner_revival_is_refused_in_both_languages() {
    let check = r#"#[test] fn cancelled_stays_cancelled() {
        let mut entry=Entry::default();
        entry.set_owner(Owner::Inactive); entry.set_owner(Owner::Active);
        assert_eq!(entry.phase,Phase::Cancelled);
    }"#;
    let good = include_str!(concat!(env!("OUT_DIR"), "/wire.rs"));
    assert!(support::rust_source("owner-good", good, check));
    let seed = support::replace_once(good, "entry.phase=Phase::Cancelled;", "");
    assert!(!support::rust_source("owner-seed", &seed, check));
    let rows = [
        json!({"bytes":write(&fixture(&json!({})).0,&mut Work::default()).unwrap(),"typed":true,
        "context":{"session":"7","generation":"3","carrier_generation":"3","suspended":false,"retired_generation":"0"},
        "entries":[["11",{"session":"7","generation":"3","carrier_generation":"3","owner":0,"phase":0}]],
        "transitions":[2,0]}),
    ];
    let good = DEVELOPMENT_PAGE_MODULE;
    assert_eq!(
        support::page_source("owner-good", &rows, good)[0]["decision"]["verdict"],
        Verdict::Cancelled as u8
    );
    let seed = support::replace_once(
        good,
        "if(cancel) entry.phase=Phase.Cancelled;",
        "if(cancel) {}",
    );
    assert_ne!(
        support::page_source("owner-seed", &rows, &seed)[0]["decision"]["verdict"],
        Verdict::Cancelled as u8
    );
}

#[test]
fn retirement_names_generation_and_ends_every_call() {
    for failure in [
        Failure::Trap,
        Failure::TurnLimit,
        Failure::VersionDisagreement,
        Failure::Retired,
    ] {
        let mut state = Reference::new(7);
        let old = state.start();
        let next = state.start();
        let correlations: Vec<_> = (0..3)
            .map(|n| state.issue(old, &format!("source{n}"), 3, 0).unwrap())
            .collect();
        let next_call = state.issue(next, "next", 3, 0).unwrap();
        let mut frame = fixture(&json!({})).0;
        frame.envelope.generation = old;
        frame.envelope.correlation = 0;
        frame.message = Message::Control {
            failure,
            detail: "generation ended; reload".into(),
        };
        let (_, decision, ended) = state.receive(
            old,
            3,
            &write(&frame, &mut Work::default()).unwrap(),
            |_, _| true,
            &mut Work::default(),
        );
        assert_eq!(decision.verdict, Verdict::Control);
        assert_eq!(ended.len(), 3);
        assert_eq!(state.outstanding(), 1);
        let mut ended = ended;
        ended.sort_by_key(|e| e.correlation);
        for (n, end) in ended.iter().enumerate() {
            assert_eq!(end.correlation, correlations[n]);
            assert_eq!(end.source, format!("source{n}"));
            assert_eq!(end.failure, failure);
        }
        frame = fixture(&json!({})).0;
        frame.envelope.generation = old;
        frame.envelope.correlation = correlations[0];
        assert_eq!(
            state
                .receive(
                    old,
                    3,
                    &write(&frame, &mut Work::default()).unwrap(),
                    |_, _| true,
                    &mut Work::default()
                )
                .1
                .verdict,
            Verdict::Retired
        );
        frame.envelope.generation = next;
        frame.envelope.correlation = next_call;
        assert_eq!(
            state
                .receive(
                    next,
                    3,
                    &write(&frame, &mut Work::default()).unwrap(),
                    |_, _| true,
                    &mut Work::default()
                )
                .1
                .verdict,
            Verdict::Accepted
        );
        assert_eq!(state.outstanding(), 0);
    }
}

#[test]
fn seeded_retirement_leaking_calls_fails_both_references() {
    let check = r#"#[test] fn retire_all() {
        let mut state=Reference::new(7);let generation=state.start();
        for n in 0..3 {state.issue(generation,&format!("source{n}"),3,0).unwrap();}
        let ended=state.retire(generation,Failure::Trap);
        assert_eq!(ended.len(),3);assert_eq!(state.outstanding(),0);
    }"#;
    let good = include_str!(concat!(env!("OUT_DIR"), "/wire.rs"));
    assert!(support::rust_source("retire-good", good, check));
    let seed = support::replace_once(
        good,
        "if entry.carrier_generation != generation {",
        "if true {",
    );
    assert!(!support::rust_source("retire-seed", &seed, check));
    for failure in [
        Failure::Trap,
        Failure::TurnLimit,
        Failure::Retired,
        Failure::VersionDisagreement,
    ] {
        let mut frame = fixture(&json!({"message":"Control"})).0;
        frame.message = Message::Control {
            failure,
            detail: "reload".into(),
        };
        let rows = [json!({"retirement":true,"bytes":write(&frame,&mut Work::default()).unwrap()})];
        let check = |got: &[Value]| {
            got[0]["remaining"] == 0
                && got[0]["ended"].as_array().unwrap().len() == 3
                && got[0]["late"]["verdict"] == Verdict::Retired as u8
                && got[0]["unaffected"]["verdict"] == Verdict::Accepted as u8
        };
        let good = DEVELOPMENT_PAGE_MODULE;
        assert!(check(&support::page(
            &format!("retire-good-{failure:?}"),
            &rows
        )));
        let seed = support::replace_once(
            good,
            "if(entry.carrier_generation===generation)",
            "if(false)",
        );
        assert!(!check(&support::page_source(
            &format!("retire-seed-{failure:?}"),
            &rows,
            &seed
        )));
    }
}

#[test]
fn ended_correlation_is_consumed_across_restart() {
    let mut state = Reference::new(7);
    let generation = state.start();
    let correlation = state.issue(generation, "first", 3, 0).unwrap();
    let mut frame = fixture(&json!({})).0;
    frame.envelope.generation = generation;
    frame.envelope.correlation = correlation;
    let bytes = write(&frame, &mut Work::default()).unwrap();
    assert_eq!(
        state
            .receive(generation, 3, &bytes, |_, _| true, &mut Work::default())
            .1
            .verdict,
        Verdict::Accepted
    );
    assert_eq!(
        state
            .receive(generation, 3, &bytes, |_, _| true, &mut Work::default())
            .1
            .verdict,
        Verdict::Consumed
    );
    state.retire(generation, Failure::Retired);
    let next = state.start();
    let new_call = state.issue(next, "next", 3, 0).unwrap();
    assert!(next > generation && new_call > correlation);
    assert_ne!(
        state
            .receive(next, 3, &bytes, |_, _| true, &mut Work::default())
            .1
            .verdict,
        Verdict::Accepted
    );
}

#[test]
fn seeded_restart_reuse_and_ended_history_growth_are_refused() {
    let check = r#"#[test] fn history_law() {
        let mut sizes=Vec::new();
        for past in [8,512] {
            let mut state=Reference::new(7);let generation=state.start();let mut last=0;
            for _ in 0..past {
                last=state.issue(generation,"query",3,0).unwrap();
                let frame=Frame{envelope:Envelope{version:VERSION,session:7,generation,correlation:last},message:Message::Reply{failure:Failure::None,detail:String::new(),payload:vec![]}};
                let bytes=write(&frame,&mut Work::default()).unwrap();
                assert_eq!(state.receive(generation,3,&bytes,|_,_|true,&mut Work::default()).1.verdict,Verdict::Accepted);
                assert_eq!(state.receive(generation,3,&bytes,|_,_|true,&mut Work::default()).1.verdict,Verdict::Consumed);
            }
            sizes.push(state.remembered());assert_eq!(state.outstanding(),0);
            state.retire(generation,Failure::Retired);
            let next=state.start();assert!(next>generation);
            assert!(state.issue(next,"next",3,0).unwrap()>last);
        }
        assert_eq!(sizes,[3,3]);
    }"#;
    let good = include_str!(concat!(env!("OUT_DIR"), "/wire.rs"));
    assert!(support::rust_source("history-good", good, check));
    let seed = support::replace_once(
        good,
        "pub fn start(&mut self)->u64 {",
        "pub fn start(&mut self)->u64 { self.last_generation=0;self.last_correlation=None;",
    );
    assert!(!support::rust_source("history-reuse-seed", &seed, check));
    let rows:Vec<_>=[8,512].iter().map(|past|json!({"history":past,"bytes":write(&fixture(&json!({})).0,&mut Work::default()).unwrap()})).collect();
    let check = |got: &[Value]| {
        got.iter().all(|r| {
            r["ended"]["verdict"] == Verdict::Consumed as u8
                && r["monotonic"] == true
                && r["late"]["verdict"] != Verdict::Accepted as u8
        }) && got[0]["remembered"] == got[1]["remembered"]
    };
    assert!(check(&support::page("history-good", &rows)));
    let seed = support::replace_once(
        DEVELOPMENT_PAGE_MODULE,
        "start() {",
        "start() {this.lastGeneration=0n;this.lastCorrelation=0n;",
    );
    assert!(!check(&support::page_source(
        "history-reuse-seed",
        &rows,
        &seed
    )));
    eprintln!("history P=8,512: remembered=3,3; no ended entries");
}

#[test]
fn value_checker_runs_only_after_admission() {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/cases.json"))).unwrap();
    for case in &cases {
        let (frame, c, entries) = fixture(case);
        let mut bytes = write(&frame, &mut Work::default()).unwrap();
        corrupt(&mut bytes, case);
        let mut calls = 0;
        let (_, decision) = receive(
            &mut Table { entries: &entries },
            c,
            &bytes,
            |_, _| {
                calls += 1;
                true
            },
            &mut Work::default(),
        );
        let expected = usize::from(
            decision.verdict == Verdict::Accepted
                && matches!(
                    frame.message,
                    Message::Reply {
                        failure: Failure::None,
                        ..
                    }
                ),
        );
        assert_eq!(calls, expected, "{} decoded before admission", case["name"]);
    }
}

#[test]
fn seeded_early_value_checks_and_throwing_checker_are_refused() {
    let check = r#"#[test] fn admission_first() {
        let mut checks=0;let entries=Entries::default();
        let frame=Frame{envelope:Envelope{version:VERSION,session:8,generation:3,correlation:11},message:Message::Reply{failure:Failure::None,detail:String::new(),payload:vec![255]}};
        let c=Context{session:7,generation:3,carrier_generation:3,retired_generation:0,highest_correlation:0,suspended:false};
        let (_,d)=receive(&mut Table{entries:&entries,},c,&write(&frame,&mut Work::default()).unwrap(),|_,_|{checks+=1;true},&mut Work::default());
        assert_eq!(d.verdict,Verdict::WrongSession);assert_eq!(checks,0);
    }"#;
    let good = include_str!(concat!(env!("OUT_DIR"), "/wire.rs"));
    assert!(support::rust_source("admission-good", good, check));
    let start = good
        .find("            let (mut decision, entry) = admitted")
        .unwrap();
    let end = good[start..]
        .find("            (Some(frame), decision)")
        .unwrap()
        + start;
    let mut seed = good.to_string();
    seed.replace_range(start..end,"            let decision=matching(table,context,&frame,check(&Entry::default(),&frame));\n");
    assert!(!support::rust_source("early-check-seed", &seed, check));
    let row = json!({"bytes":write(&fixture(&json!({})).0,&mut Work::default()).unwrap(),"typed":true,"throwChecker":true,
        "context":{"session":"7","generation":"3","carrier_generation":"3","retired_generation":"0","suspended":false},
        "entries":[["11",{"session":"7","generation":"3","carrier_generation":"3","owner":0,"phase":0}]]});
    let good = support::page("throwing-checker", std::slice::from_ref(&row));
    assert_eq!(good[0]["decision"]["verdict"], Verdict::CommitRefused as u8);
    assert_eq!(good[0]["decision"]["checks"], 1);
    let mut refused = row;
    refused["throwChecker"] = false.into();
    refused["bytes"] =
        json!(write(&fixture(&json!({"session":8})).0, &mut Work::default()).unwrap());
    let good = DEVELOPMENT_PAGE_MODULE;
    assert_eq!(
        support::page_source("admission-good", &[refused.clone()], good)[0]["decision"]["checks"],
        0
    );
    let seed=support::replace_once(good,"const admission=admitted(table,context,frame,true,work);let decision=admission.decision;","const admission=admitted(table,context,frame,check(frame),work);let decision=admission.decision;");
    assert_ne!(
        support::page_source("early-check-seed", &[refused], &seed)[0]["decision"]["checks"],
        0
    );
}

#[test]
fn admitted_entry_and_frame_choose_mixed_signatures_out_of_order() {
    let (mut frame, c, mut entries) = fixture(&json!({}));
    entries.insert(
        12,
        Entry {
            signature: 1,
            ..entries[&11]
        },
    );
    for (correlation, value, wanted) in [
        (12, exact_plan::Value::Number(3.), Verdict::Accepted),
        (11, exact_plan::Value::Number(3.), Verdict::CommitRefused),
    ] {
        frame.envelope.correlation = correlation;
        frame.message = Message::Reply {
            failure: Failure::None,
            detail: String::new(),
            payload: value.to_bytes(),
        };
        let (_, decision) = receive(
            &mut Table { entries: &entries },
            c,
            &write(&frame, &mut Work::default()).unwrap(),
            |entry, frame| {
                assert_eq!(entry.session, 7);
                assert_eq!(entry.phase, Phase::Live);
                let Message::Reply { payload, .. } = &frame.message else {
                    panic!("not a reply")
                };
                let value = exact_plan::Value::from_bytes(payload).unwrap();
                match entry.signature {
                    1 => matches!(value, exact_plan::Value::Number(_)),
                    0 => value.as_str().is_some(),
                    _ => false,
                }
            },
            &mut Work::default(),
        );
        assert_eq!(decision.verdict, wanted);
    }
}

#[test]
fn seeded_wrong_admitted_entry_fails_mixed_signature_checks() {
    let check = r#"#[test] fn call_entry() {
        let entry=Entry{session:7,generation:3,carrier_generation:3,..Entry::default()};
        let entries=Entries::from([(11,entry),(12,Entry{signature:1,..entry})]);
        let c=Context{session:7,generation:3,carrier_generation:3,suspended:false,retired_generation:0,highest_correlation:12};
        for correlation in [12,11] {
            let frame=Frame{envelope:Envelope{version:VERSION,session:7,generation:3,correlation},message:Message::Reply{failure:Failure::None,detail:String::new(),payload:vec![42]}};
            let (_,d)=receive(&mut Table{entries:&entries,},c,&write(&frame,&mut Work::default()).unwrap(),|entry,frame|entry.session==7 && entry.signature==1,&mut Work::default());
            assert_eq!(d.verdict,if correlation==12 {Verdict::Accepted}else {Verdict::CommitRefused});
        }
    }"#;
    let good = include_str!(concat!(env!("OUT_DIR"), "/wire.rs"));
    assert!(support::rust_source("signature-good", good, check));
    let seed = support::replace_once(
        good,
        "check(&entry.unwrap(), &frame)",
        "check(&Entry::default(), &frame)",
    );
    assert!(!support::rust_source("signature-seed", &seed, check));
    let wrong_signature = support::replace_once(
        good,
        "check(&entry.unwrap(), &frame)",
        "check(&Entry{signature:0,..entry.unwrap()}, &frame)",
    );
    assert!(!support::rust_source(
        "wrong-call-signature-seed",
        &wrong_signature,
        check
    ));
    let mut rows = vec![];
    for correlation in [12, 11] {
        let mut frame = fixture(&json!({})).0;
        frame.envelope.correlation = correlation;
        frame.message = Message::Reply {
            failure: Failure::None,
            detail: String::new(),
            payload: exact_plan::Value::Number(3.).to_bytes(),
        };
        rows.push(json!({"bytes":write(&frame,&mut Work::default()).unwrap(),
            "signatures":{"0":exact_plan::Value::str("answer").to_bytes(),"1":exact_plan::Value::Number(3.).to_bytes()},
            "context":{"session":"7","generation":"3","carrier_generation":"3","suspended":false},
            "entries":[["11",{"session":"7","generation":"3","carrier_generation":"3","owner":0,"phase":0}],
                ["12",{"session":"7","generation":"3","carrier_generation":"3","owner":0,"phase":0,"signature":"1"}]]}));
    }
    let check = |got: &[Value]| {
        got[0]["decision"]["verdict"] == Verdict::Accepted as u8
            && got[1]["decision"]["verdict"] == Verdict::CommitRefused as u8
    };
    assert!(check(&support::page_source(
        "signature-good",
        &rows,
        DEVELOPMENT_PAGE_MODULE
    )));
    let seed = support::replace_once(
        DEVELOPMENT_PAGE_MODULE,
        "check(frame,admission.entry)",
        "check(frame,{session:0n})",
    );
    let wrong_signature = support::replace_once(
        DEVELOPMENT_PAGE_MODULE,
        "check(frame,admission.entry)",
        "check(frame,{...admission.entry,signature:0n})",
    );
    let wrong = support::page_source("wrong-call-signature-seed", &rows, &wrong_signature);
    assert_ne!(wrong[0]["decision"]["verdict"], Verdict::Accepted as u8);
    assert!(!check(&support::page_source(
        "signature-seed",
        &rows,
        &seed
    )));
}

#[test]
fn seeded_second_reply_cannot_apply_twice_in_version_one() {
    let frame = fixture(&json!({})).0;
    let rows = [json!({"bytes":write(&frame,&mut Work::default()).unwrap(),"oneShot":true})];
    let good = support::page("one-shot-good", &rows);
    assert_eq!(good[0]["applications"], 1);
    assert_eq!(good[0]["checks"], 1);
    assert_eq!(
        good[0]["decisions"],
        json!([Verdict::Accepted as u8, Verdict::Consumed as u8])
    );
    let check = r#"#[test] fn second_reply() {
        let mut state=Reference::new(7);let generation=state.start();let correlation=state.issue(generation,"query",3,0).unwrap();
        let frame=Frame{envelope:Envelope{version:VERSION,session:7,generation,correlation},message:Message::Reply{failure:Failure::None,detail:String::new(),payload:vec![]}};
        let bytes=write(&frame,&mut Work::default()).unwrap();let mut applications=0;
        for _ in 0..2 {if state.receive(generation,3,&bytes,|_,_|true,&mut Work::default()).1.verdict==Verdict::Accepted {applications+=1;}}
        assert_eq!(applications,1);
    }"#;
    let good = include_str!(concat!(env!("OUT_DIR"), "/wire.rs"));
    assert!(support::rust_source("one-shot-good", good, check));
    let seed = support::replace_once(good, "if decision.spend {", "if false && decision.spend {");
    assert!(!support::rust_source("one-shot-seed", &seed, check));
    let seed = support::replace_once(
        DEVELOPMENT_PAGE_MODULE,
        "if(failure===undefined&&result.decision.spend)",
        "if(false&&failure===undefined&&result.decision.spend)",
    );
    assert_ne!(
        support::page_source("one-shot-seed", &rows, &seed)[0]["applications"],
        1
    );
}

#[test]
fn compact_reference_drops_cancelled_history_at_the_owner_transition() {
    let mut sizes = Vec::new();
    for past in [8, 512] {
        let mut state = Reference::new(7);
        let generation = state.start();
        for _ in 0..past {
            let correlation = state.issue(generation, "query", 3, 0).unwrap();
            assert!(state.set_owner(correlation, Owner::Inactive));
            assert_eq!(
                state.outstanding(),
                0,
                "cancelled calls remained outstanding"
            );
            assert!(!state.set_owner(correlation, Owner::Active));
            let mut frame = fixture(&json!({})).0;
            frame.envelope.generation = generation;
            frame.envelope.correlation = correlation;
            let (_, decision, _) = state.receive(
                generation,
                3,
                &write(&frame, &mut Work::default()).unwrap(),
                |_, _| panic!("cancelled call decoded a value"),
                &mut Work::default(),
            );
            assert_eq!(decision.verdict, Verdict::Consumed);
            assert!(!decision.spend);
        }
        sizes.push(state.remembered());
    }
    assert_eq!(sizes, [3, 3]);
}

#[test]
fn seeded_retained_cancellation_history_is_refused() {
    let check = r#"#[test] fn cancel_drops_history() {
        for past in [8,512] {
            let mut state=Reference::new(7);let generation=state.start();
            for _ in 0..past {
                let correlation=state.issue(generation,"query",3,0).unwrap();assert!(state.set_owner(correlation,Owner::Inactive));
                assert_eq!(state.outstanding(),0);assert_eq!(state.remembered(),3);
                assert!(!state.set_owner(correlation,Owner::Active));
            }
        }
    }"#;
    let good = include_str!(concat!(env!("OUT_DIR"), "/wire.rs"));
    assert!(support::rust_source(
        "cancellation-history-good",
        good,
        check
    ));
    let seed = support::replace_once(good, "if cancelled {", "if false && cancelled {");
    assert!(!support::rust_source(
        "cancellation-history-seed",
        &seed,
        check
    ));
    let frame = fixture(&json!({})).0;
    let rows: Vec<_> = [8, 512]
        .iter()
        .map(
            |past| json!({"cancellation":past,"bytes":write(&frame,&mut Work::default()).unwrap()}),
        )
        .collect();
    for got in support::page("cancellation-history-good", &rows) {
        assert_eq!(got["remembered"], 3);
        assert_eq!(got["checks"], 0);
        assert_eq!(got["last"], Verdict::Consumed as u8);
    }
    let check = |got: &[Value]| {
        got.iter().all(|row| {
            row["remembered"] == 3
                && row["checks"] == 0
                && row["last"] == Verdict::Consumed as u8
                && row["retained"] == 0
                && row["revivals"] == 0
        })
    };
    assert!(check(&support::page_source(
        "cancellation-history-good",
        &rows,
        DEVELOPMENT_PAGE_MODULE
    )));
    let seed = support::replace_once(
        DEVELOPMENT_PAGE_MODULE,
        "if(cancelled) {this.spend(correlation);}",
        "if(cancelled) {}",
    );
    assert!(!check(&support::page_source(
        "cancellation-history-seed",
        &rows,
        &seed
    )));
}

#[test]
fn generation_failure_retires_all_calls_before_a_value_checker_runs() {
    for framing_failure in [true, false] {
        let mut state = Reference::new(7);
        let generation = state.start();
        let calls: Vec<_> = (0..3)
            .map(|n| state.issue(generation, &format!("query{n}"), 3, 0).unwrap())
            .collect();
        let mut frame = fixture(&json!({})).0;
        frame.envelope.generation = generation;
        frame.envelope.correlation = calls[0];
        if framing_failure {
            frame.envelope.version += 1;
        } else {
            frame.envelope.correlation = 0;
            frame.message = Message::Control {
                failure: Failure::Trap,
                detail: "trapped".into(),
            };
        }
        let (_, decision, ended) = state.receive(
            generation,
            3,
            &write(&frame, &mut Work::default()).unwrap(),
            |_, _| panic!("generation failure decoded a value"),
            &mut Work::default(),
        );
        assert_eq!(state.outstanding(), 0);
        assert_eq!(ended.len(), 3);
        let failure = if framing_failure {
            Failure::VersionDisagreement
        } else {
            Failure::Trap
        };
        assert!(ended.iter().all(|e| e.failure == failure));
        assert_eq!(
            decision.verdict,
            if framing_failure {
                Verdict::VersionDisagreement
            } else {
                Verdict::Control
            }
        );
    }
    let mut state = Reference::new(7);
    let generation = state.start();
    let correlation = state.issue(generation, "first", 3, 0).unwrap();
    state.issue(generation, "other", 3, 0).unwrap();
    let mut frame = fixture(&json!({})).0;
    frame.envelope.generation = generation;
    frame.envelope.correlation = correlation;
    frame.message = Message::Reply {
        failure: Failure::Unavailable,
        detail: "unavailable".into(),
        payload: vec![],
    };
    let (_, decision, ended) = state.receive(
        generation,
        3,
        &write(&frame, &mut Work::default()).unwrap(),
        |_, _| panic!("typed failure decoded a value"),
        &mut Work::default(),
    );
    assert_eq!(decision.verdict, Verdict::Accepted);
    assert_eq!(state.outstanding(), 1);
    assert!(ended.is_empty());
}

#[test]
fn ended_bursts_release_their_map_storage() {
    let mut slots = Vec::new();
    for past in [8, 512] {
        let mut state = Reference::new(7);
        let generation = state.start();
        let initial = state.retained_slots();
        let calls: Vec<_> = (0..past)
            .map(|_| state.issue(generation, "query", 3, 0).unwrap())
            .collect();
        for correlation in calls {
            let mut frame = fixture(&json!({})).0;
            frame.envelope.generation = generation;
            frame.envelope.correlation = correlation;
            assert_eq!(
                state
                    .receive(
                        generation,
                        3,
                        &write(&frame, &mut Work::default()).unwrap(),
                        |_, _| true,
                        &mut Work::default()
                    )
                    .1
                    .verdict,
                Verdict::Accepted
            );
        }
        assert_eq!(
            state.retained_slots(),
            initial,
            "ended calls retained map buckets"
        );
        slots.push(state.retained_slots());
    }
    assert_eq!(slots[0], slots[1]);
    eprintln!("ended bursts P=8,512: retained map slots={slots:?}");
}

#[test]
fn seeded_empty_map_storage_growth_is_refused() {
    let check = r#"#[test] fn storage_law() {
        for past in [8,512] {
            let mut state=Reference::new(7);let generation=state.start();let slots=state.retained_slots();
            let calls:Vec<_>=(0..past).map(|_|state.issue(generation,"query",3,0).unwrap()).collect();
            for correlation in calls {
                let frame=Frame{envelope:Envelope{version:VERSION,session:7,generation,correlation},message:Message::Reply{failure:Failure::None,detail:String::new(),payload:vec![]}};
                state.receive(generation,3,&write(&frame,&mut Work::default()).unwrap(),|_,_|true,&mut Work::default());
            }
            assert_eq!(state.remembered(),3);assert_eq!(state.retained_slots(),slots);
        }
    }"#;
    let good = include_str!(concat!(env!("OUT_DIR"), "/wire.rs"));
    assert!(support::rust_source("map-storage-good", good, check));
    let seed = support::replace_once(
        good,
        "if self.raw.capacity() > 4 * self.raw.len() {",
        "if false {",
    );
    assert!(!support::rust_source(
        "map-storage-growth-seed",
        &seed,
        check
    ));
}

#[test]
fn seeded_string_expression_predicates_are_refused_by_the_generator() {
    let table: toml::Value = include_str!("../tables/call.toml").parse().unwrap();
    let string = toml::Value::String("m.envelope.session != c.session".into());
    let result = std::panic::catch_unwind(|| policy::emit(&table, &string, false));
    let error = result.unwrap_err();
    let message = error
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| error.downcast_ref::<&str>().copied())
        .unwrap();
    assert!(
        message.contains("predicate is a structured node"),
        "{message}"
    );
}
