#[allow(dead_code)]
#[path = "../generation.rs"]
mod generation;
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
            assert_eq!(work.lookups.get(), 1 + 2 * (n as usize - 1));
            assert!(work.lookups.get() <= 1 + 4 * n as usize);
            eprintln!("Rust N={n} P={past}: match_keys=1 start=1 issue=3 reply=4 cancel=3 retire_keys={} retire_bound={} time={:?}",work.lookups.get(),1+4*n,started.elapsed());
            rows.push(json!({"lifecycleLaw":true,"n":n,"past":past,"bytes":write(&frame(8,1,1),&mut Work::default()).unwrap()}));
        }
    }
    for result in support::page_source("lifecycle-laws", &rows, DEVELOPMENT_PAGE_MODULE) {
        assert_eq!(result["cancel_keys"], 3);
        assert_eq!(result["reply_keys"], 4);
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
            "Ok(bytes.to_vec())",
            "let _duplicate=bytes.to_vec();Ok(bytes.to_vec())",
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
    // receive plus direct matching each do one key access.
    let check = |got: &[Value]| got.iter().all(|row| row["counts"]["lookups"] == 2);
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
    let good = "/*primitives*/ /*read-view*/ /*write-view*/ /*entry-work*/ /*reference-work*/";
    assert!(generation::script(good, true).is_ok());
    for hook in [
        "/*primitives*/",
        "/*read-view*/",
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
