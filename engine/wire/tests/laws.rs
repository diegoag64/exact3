#[allow(dead_code)]
#[path = "../adverse.rs"]
mod generation;
#[path = "../policy.rs"]
#[allow(dead_code)]
mod policy;
mod support;
use exact_engine_wire::*;
use serde_json::{json, Value};
use std::time::Instant;
fn frame(size: usize, correlation: u64, generation: u64) -> Frame {
    Frame {
        envelope: Envelope {
            version: VERSION,
            session: 7,
            generation,
            correlation,
        },
        message: Message::Reply {
            failure: Failure::None,
            detail: String::new(),
            payload: vec![42; size],
        },
    }
}
fn context() -> Context {
    Context {
        session: 7,
        generation: 3,
        carrier_generation: 3,
        suspended: false,
        retired_generation: 0,
        highest_correlation: 512,
    }
}
fn entry() -> Entry {
    Entry {
        session: 7,
        generation: 3,
        carrier_generation: 3,
        ..Entry::default()
    }
}
#[test]
fn primitive_laws_cover_matching_codec_issue_and_retirement() {
    let mut rows = Vec::new();
    for n in [8, 64, 512] {
        for past in [8, 512] {
            let entries: Entries = (1..=n).map(|key| (key, entry())).collect();
            entries.work().reset();
            let started = Instant::now();
            assert_eq!(
                matching(
                    &mut Table { entries: &entries },
                    context(),
                    &frame(8, 1, 3),
                    true
                )
                .verdict,
                Verdict::Accepted
            );
            assert_eq!(entries.work().lookups.get(), 1);
            let mut state = Reference::new(7);
            let work = state.work().clone();
            work.reset();
            let generation = state.start();
            assert_eq!(work.lookups.get(), 1);
            for _ in 0..past {
                let correlation = state.issue(generation, "query", 3, 0).unwrap();
                state.receive(
                    generation,
                    3,
                    &write(&frame(8, correlation, generation), &mut Work::default()).unwrap(),
                    |_, _| true,
                    &mut Work::default(),
                );
            }
            let mut correlations = Vec::new();
            for _ in 0..n {
                work.reset();
                correlations.push(state.issue(generation, "query", 3, 0).unwrap());
                assert_eq!(work.lookups.get(), 3);
            }
            let bytes =
                write(&frame(8, correlations[0], generation), &mut Work::default()).unwrap();
            work.reset();
            assert_eq!(
                state
                    .receive(generation, 3, &bytes, |_, _| true, &mut Work::default())
                    .1
                    .verdict,
                Verdict::Accepted
            );
            assert_eq!(work.lookups.get(), 4);
            let cancelled = state.issue(generation, "cancelled", 3, 0).unwrap();
            work.reset();
            assert!(state.set_owner(cancelled, Owner::Inactive));
            assert_eq!(work.lookups.get(), 3);
            work.reset();
            let ended = state.retire(generation, Failure::Trap);
            assert_eq!(ended.len(), n as usize - 1);
            assert!(work.lookups.get() > 2 * (n as usize - 1));
            assert!(work.lookups.get() <= 1 + 16 + 80 * n as usize);
            eprintln!("Rust N={n} P={past}: match_keys=1 start=1 issue=3 reply=4 cancel=3 retire_keys={} retire_bound={} time={:?}",work.lookups.get(),1+16+80*n,started.elapsed());
            rows.push(json!({"lifecycleLaw":true,"n":n,"past":past,"bytes":write(&frame(8,1,1),&mut Work::default()).unwrap()}));
        }
    }
    for result in support::page_source("lifecycle-laws", &rows, DEVELOPMENT_PAGE_MODULE) {
        assert_eq!(result["cancel_keys"], 3);
        assert_eq!(result["reply_keys"], 6);
        assert_eq!(result["issue_keys"], 3);
        assert_eq!(result["start_keys"], 1);
        assert!(
            result["retire_keys"].as_u64().unwrap() <= result["retire_bound"].as_u64().unwrap()
        );
        eprintln!("script law {result}");
    }
    for size in [8, 64] {
        let mut work = Work::default();
        let started = Instant::now();
        let m = frame(size, 1, 3);
        let bytes = write(&m, &mut work).unwrap();
        assert_eq!(read(&bytes, &mut work).unwrap(), m);
        assert_eq!(work.payload_written.get(), size);
        assert_eq!(work.payload_read.get(), size);
        eprintln!(
            "Rust B={size}: copied_write={} copied_read={} time={:?}",
            work.payload_written.get(),
            work.payload_read.get(),
            started.elapsed()
        );
        let got = support::page_source(
            &format!("primitive-codec-{size}"),
            &[json!({"bytes":bytes})],
            DEVELOPMENT_PAGE_MODULE,
        );
        assert_eq!(got[0]["counts"]["payload_written"], size);
        assert_eq!(got[0]["counts"]["payload_read"], size);
        eprintln!(
            "script B={size}: {} time_ms={}",
            got[0]["counts"], got[0]["elapsed_ms"]
        );
    }
}
fn lookup_check() -> &'static str {
    r#"#[test] fn lookup_bound() {
    for n in [8,64,512] {
        let entries:Entries=(1..=n).map(|n|(n,Entry{session:7,generation:3,carrier_generation:3,..Entry::default()})).collect();
        entries.work().reset();let mut table=Table{entries:&entries};
        assert!(table.lookup(1).is_some());assert_eq!(entries.work().lookups.get(),1);
    }
}"#
}
fn copy_check() -> &'static str {
    r#"#[test] fn copy_bound() {
    for size in [8,64] {
        let m=Frame{envelope:Envelope{version:VERSION,session:7,generation:3,correlation:1},message:Message::Reply{failure:Failure::None,detail:String::new(),payload:vec![42;size]}};
        let mut work=Work::default();let bytes=write(&m,&mut work).unwrap();assert_eq!(read(&bytes,&mut work).unwrap(),m);
        assert_eq!(work.payload_written.get(),size);assert_eq!(work.payload_read.get(),size);
    }
}"#
}
#[test]
fn unannotated_real_lookup_scan_must_fail_the_primitive_bound() {
    let good = include_str!(concat!(env!("OUT_DIR"), "/wire.rs"));
    assert!(support::rust_source(
        "primitive-lookup-good",
        good,
        lookup_check()
    ));
    let seed=support::replace_once(good,"self.entries.get(&correlation).copied()","self.entries.iter().fold(None,|found,(key,entry)|if *key==correlation{Some(*entry)}else{found})");
    assert!(
        !support::rust_source("primitive-unannotated-scan", &seed, lookup_check()),
        "unannotated scan escaped the primitive count"
    );
}
#[test]
fn unannotated_payload_copy_must_fail_the_primitive_bound() {
    let good = include_str!(concat!(env!("OUT_DIR"), "/wire.rs"));
    assert!(support::rust_source(
        "primitive-copy-good",
        good,
        copy_check()
    ));
    for (name, anchor, replacement) in [
        (
            "write",
            "bytes.copy_into(&mut self.out);",
            "let _duplicate=bytes.to_vec();bytes.copy_into(&mut self.out);",
        ),
        (
            "read",
            "Ok(bytes.to_vec().bytes.into_owned())",
            "let _duplicate=bytes.to_vec();Ok(bytes.to_vec().bytes.into_owned())",
        ),
    ] {
        let seed = support::replace_once(good, anchor, replacement);
        assert!(
            !support::rust_source(
                &format!("primitive-unannotated-{name}-copy"),
                &seed,
                copy_check()
            ),
            "unannotated {name} copy escaped"
        );
    }
}
#[test]
fn unannotated_script_scan_and_second_copies_fail_the_same_bounds() {
    let mut rows = Vec::new();
    for n in [8, 64, 512] {
        let entries:Vec<_>=(1..=n).map(|key|json!([key.to_string(),{"session":"7","generation":"3","carrier_generation":"3","owner":0,"phase":0}])).collect();
        rows.push(json!({"direct":true,"bytes":write(&frame(8,1,3),&mut Work::default()).unwrap(),"context":{"session":"7","generation":"3","carrier_generation":"3","retired_generation":"0","suspended":false},"entries":entries,"typed":true}));
    }
    let good = DEVELOPMENT_PAGE_MODULE;
    // Direct matching observes exactly one keyed access.
    let check = |got: &[Value]| got.iter().all(|row| row["counts"]["lookups"] == 1);
    assert!(check(&support::page_source(
        "primitive-page-lookup",
        &rows,
        good
    )));
    let seed=support::replace_once(good,"const entry=table.get(m.envelope.correlation);","const entry=(()=>{let found;for(const [key,value]of table)if(key===m.envelope.correlation)found=value;return found;})();");
    assert!(!check(&support::page_source(
        "primitive-page-scan-seed",
        &rows,
        &seed
    )));
    for size in [8, 64] {
        let rows = [json!({"bytes":write(&frame(size,1,3),&mut Work::default()).unwrap()})];
        let check = |got: &[Value]| {
            got[0]["counts"]["payload_written"] == size && got[0]["counts"]["payload_read"] == size
        };
        assert!(check(&support::page_source(
            &format!("primitive-page-copy-{size}"),
            &rows,
            good
        )));
        for (name, anchor, replacement) in [
            (
                "write",
                "out.set(bytes,at);",
                "const duplicate=bytes.slice();out.set(bytes,at);",
            ),
            (
                "read",
                "if(type==='bytes') return part.slice();",
                "if(type==='bytes'){const duplicate=part.slice();return part.slice();}",
            ),
        ] {
            let seed = support::replace_once(good, anchor, replacement);
            assert!(!check(&support::page_source(
                &format!("primitive-page-{name}-seed-{size}"),
                &rows,
                &seed
            )));
        }
    }
}
#[test]
fn seeded_missing_and_repeated_generation_hooks_fail_loudly() {
    let good = "/*primitives*/ /*read-view*/ /*read-result*/ /*write-view*/ /*entry-work*/ /*reference-work*/";
    assert!(generation::script(good, true).is_ok());
    for hook in [
        "/*primitives*/",
        "/*read-view*/",
        "/*read-result*/",
        "/*write-view*/",
        "/*entry-work*/",
        "/*reference-work*/",
    ] {
        assert!(generation::script(&good.replace(hook, ""), true).is_err());
        assert!(generation::script(&format!("{good}{hook}"), false).is_err());
    }
    for name in [
        "work.lookups",
        "work.payload_",
        "function tracked",
        "new Proxy",
    ] {
        assert!(!PAGE_MODULE.contains(name));
    }
    assert_eq!(
        std::mem::size_of::<Work>(),
        3 * std::mem::size_of::<usize>()
    );
}

#[test]
fn seeded_counter_storage_in_a_release_is_refused() {
    let check = r#"#[test] fn release_has_no_counter_storage() {
        assert_eq!(std::mem::size_of::<Work>(),0);
        assert_eq!(std::mem::size_of::<Entries>(),std::mem::size_of::<std::collections::HashMap<u64,Entry>>());
    }"#;
    let good = include_str!(concat!(env!("OUT_DIR"), "/wire.rs"));
    assert!(support::rust_release_source(
        "release-counters-good",
        good,
        check
    ));
    let seed = support::replace_once(
        good,
        "#[cfg(debug_assertions)]\n    pub lookups:",
        "pub lookups:",
    );
    assert!(!support::rust_release_source(
        "release-counter-storage-seed",
        &seed,
        check
    ));
}

#[test]
fn surviving_calls_bound_storage_and_charge_reclamation_and_retirement() {
    for n in [8, 64, 512] {
        for other in [false, true] {
            let started = Instant::now();
            let mut s = Reference::new(7);
            let g = s.start();
            let survivor_generation = if other { s.start() } else { g };
            let survivor = s.issue(survivor_generation, "survivor", 3, 0).unwrap();
            let work = s.work().clone();
            work.reset();
            let calls: Vec<_> = (0..n).map(|_| s.issue(g, "burst", 3, 0).unwrap()).collect();
            let peak = s.retained_slots();
            for a in calls {
                let bytes = write(&frame(8, a, g), &mut Work::default()).unwrap();
                assert_eq!(
                    s.receive(g, 3, &bytes, |_, _| true, &mut Work::default())
                        .1
                        .verdict,
                    Verdict::Accepted
                );
                assert!(
                    s.retained_slots() <= 4 * (s.remembered() - 2),
                    "peak allocation retained with one survivor"
                );
            }
            let burst = work.lookups.get();
            assert!(
                burst <= 64 * n as usize + 64,
                "reclamation exceeds amortized law: {burst}"
            );
            assert!(burst > 7 * n as usize, "reclamation work was not counted");
            assert!(s.retained_slots() < peak);
            work.reset();
            let ended = s.retire(g, Failure::Trap);
            let retire = work.lookups.get();
            assert!(retire <= 1 + 12 * 2 + 40, "retirement traversal bound");
            assert!(retire >= 3, "bucket traversal not charged");
            assert_eq!(ended.len(), usize::from(!other));
            assert_eq!(s.outstanding(), usize::from(other));
            if other {
                assert_eq!(
                    s.retire(survivor_generation, Failure::Trap)[0].correlation,
                    survivor
                );
            }
            eprintln!("storage N={n} other_generation={other}: burst_work={burst} <= {}, retire_work={retire}, slots={}, elapsed={:?}",64*n+64,s.retained_slots(),started.elapsed());
        }
    }
}

#[test]
fn seeded_survivor_storage_and_uncharged_reclamation_are_refused() {
    let check = r#"#[test] fn storage_with_survivor() {
      for n in [8,64,512] {let mut s=Reference::new(7);let g=s.start();s.issue(g,"survivor",3,0).unwrap();let w=s.work().clone();w.reset();
        let calls:Vec<_>=(0..n).map(|_|s.issue(g,"burst",3,0).unwrap()).collect();
        for a in calls {let f=Frame{envelope:Envelope{version:VERSION,session:7,generation:g,correlation:a},message:Message::Reply{failure:Failure::None,detail:String::new(),payload:vec![]}};let bytes=write(&f,&mut Work::default()).unwrap();s.receive(g,3,&bytes,|_,_|true,&mut Work::default());assert!(s.retained_slots()<=4*(s.remembered()-2));}
        assert!(w.lookups.get()>7*n);assert!(w.lookups.get()<=64*n+64);
      }
    }"#;
    let source = include_str!(concat!(env!("OUT_DIR"), "/wire.rs"));
    assert!(support::rust_source("survivor-storage", source, check));
    for (anchor, replacement) in [
        (
            "if self.raw.capacity() > 4 * self.raw.len() {",
            "if false {",
        ),
        (
            "self.lookups.set(self.lookups.get() + n);",
            "self.lookups.set(self.lookups.get() + usize::from(n==1));",
        ),
    ] {
        let seed = support::replace_once(source, anchor, replacement);
        assert!(!support::rust_source("survivor-storage-seed", &seed, check));
    }
    let rows: Vec<_> = [8, 64, 512]
        .into_iter()
        .flat_map(|n| {
            [false, true].map(|other| json!({"survivorStorage":true,"n":n,"other":other}))
        })
        .collect();
    let accepts = |got: &[Value]| {
        got.len() == rows.len()
            && got.iter().zip(&rows).all(|(g, r)| {
                g["bounded"] == true
                    && g["burst"].as_u64().is_some_and(|n| {
                        n <= 128 * r["n"].as_u64().unwrap() + 128
                            && n > 9 * r["n"].as_u64().unwrap()
                    })
                    && g["remaining"] == usize::from(r["other"] == true)
                    && g["ended"] == usize::from(r["other"] != true)
                    && g["retire"].as_u64().is_some_and(|n| n <= 1 + 16 * 2 + 80)
            })
    };
    let got = support::page("survivor-storage", &rows);
    assert!(accepts(&got), "{got:?}");
    for row in got {
        eprintln!("script survivor storage {row}");
    }
    for (anchor, replacement) in [
        ("if(this.peak>4*this.size)", "if(false)"),
        (
            "this.work.lookups+=8*this.peak+this.size-1;",
            "this.work.lookups+=0;",
        ),
    ] {
        let seed = support::replace_once(DEVELOPMENT_PAGE_MODULE, anchor, replacement);
        assert!(!accepts(&support::page_source(
            "survivor-storage-seed",
            &rows,
            &seed
        )));
    }
}

#[test]
fn seeded_chained_copies_cannot_escape_the_payload_bound() {
    let source = include_str!(concat!(env!("OUT_DIR"), "/wire.rs"));
    let seed = support::replace_once(source, "bytes.to_vec()", "bytes.to_vec().clone()");
    assert!(!support::rust_source(
        "chained-copy-seed",
        &seed,
        copy_check()
    ));
    for size in [8, 64] {
        let rows = [json!({"bytes":write(&frame(size,1,3),&mut Work::default()).unwrap()})];
        let source = support::replace_once(
            DEVELOPMENT_PAGE_MODULE,
            "return part.slice();",
            "return part.slice().slice();",
        );
        let got = support::page_source("chained-copy-seed", &rows, &source);
        assert_ne!(
            got[0]["counts"]["payload_read"], size,
            "second slice copied payload without being counted"
        );
    }
}

#[test]
fn seeded_lifecycle_generation_hook_is_attached_once() {
    let source = "class Reference {/*lifecycle*/}";
    assert_eq!(
        generation::attach(source, "/*lifecycle*/", "spend(){}"),
        Ok("class Reference {spend(){}}".into())
    );
    for source in ["class Reference {}", "/*lifecycle*/ /*lifecycle*/"] {
        let error = generation::attach(source, "/*lifecycle*/", "spend(){}").unwrap_err();
        assert!(error.contains("expected one hook"));
    }
}
