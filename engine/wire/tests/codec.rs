mod support;
use exact_engine_wire::*;
use serde_json::json;
include!(concat!(env!("OUT_DIR"), "/samples.rs"));
#[test]
fn generated_messages_have_identical_rust_and_page_bytes_and_transfer() {
    let samples = specimens();
    let rows: Vec<_> = samples
        .iter()
        .map(|m| {
            let mut work = Work::default();
            let bytes = write(m, &mut work).unwrap();
            let decoded = read(&bytes, &mut work).unwrap();
            assert_eq!(&decoded, m);
            json!({"bytes":bytes})
        })
        .collect();
    let page = support::page("codec", &rows);
    assert_eq!(page.len(), samples.len());
    assert_eq!(samples.len(), 6);
    for (row, got) in rows.iter().zip(&page) {
        assert_eq!(row["bytes"], got["bytes"]);
    }
}
#[test]
fn every_failure_and_delivery_verdict_round_trips() {
    let mut frames = vec![];
    let schema: toml::Value = include_str!("../tables/call.toml").parse().unwrap();
    for i in 0..schema["enum"]["Failure"].as_array().unwrap().len() {
        frames.push(Frame {
            envelope: specimens()[0].envelope.clone(),
            message: Message::Reply {
                failure: Failure::decode(i as u8).unwrap(),
                detail: "cause".into(),
                payload: vec![3],
            },
        });
    }
    for i in 0..schema["enum"]["Verdict"].as_array().unwrap().len() {
        frames.push(Frame {
            envelope: specimens()[0].envelope.clone(),
            message: Message::Delivery {
                verdict: Verdict::decode(i as u8).unwrap(),
            },
        });
    }
    let rows: Vec<_> = frames
        .iter()
        .map(|m| json!({"bytes":write(m,&mut Work::default()).unwrap()}))
        .collect();
    let got = support::page("enums", &rows);
    for ((m, row), page) in frames.iter().zip(&rows).zip(&got) {
        assert_eq!(
            read(
                &write(m, &mut Work::default()).unwrap(),
                &mut Work::default()
            )
            .unwrap(),
            *m
        );
        assert_eq!(row["bytes"], page["bytes"]);
    }
}
#[test]
fn seeded_reader_accepting_trailing_bytes_is_refused() {
    let check = r#"#[test] fn exact_length() {
        let m=Frame{envelope:Envelope{version:VERSION,session:7,generation:3,correlation:1},message:Message::Cancelled{}};
        let mut bytes=write(&m,&mut Work::default()).unwrap();bytes.push(0);
        assert_eq!(read(&bytes,&mut Work::default()),Err(Failure::Malformed));
    }"#;
    let good = include_str!(concat!(env!("OUT_DIR"), "/wire.rs"));
    assert!(support::rust_source("reader-exact-good", good, check));
    let seed = support::replace_once(
        good,
        "if r.at!=input.len(){return Err(Failure::Malformed)}",
        "",
    );
    assert!(!support::rust_source("reader-exact-seed", &seed, check));
}
#[test]
fn seeded_page_reader_accepting_trailing_bytes_is_refused() {
    let mut bytes = write(&specimens().remove(0), &mut Work::default()).unwrap();
    bytes.push(0);
    let rows = [json!({"bytes":bytes})];
    let good = DEVELOPMENT_PAGE_MODULE;
    let seed = support::replace_once(
        good,
        "if(at!==bytes.length)throw Failure.Malformed;",
        "if(false)throw Failure.Malformed;",
    );
    let check = |result: &[serde_json::Value]| result[0]["error"] == Failure::Malformed as u8;
    assert!(check(&support::page_source(
        "page-trailing-law",
        &rows,
        good
    )));
    assert!(!check(&support::page_source(
        "page-trailing-seed",
        &rows,
        &seed
    )));
}
#[test]
fn every_truncated_prefix_and_invalid_tag_is_refused_in_both_readers() {
    let mut rows = vec![];
    for m in specimens() {
        let bytes = write(&m, &mut Work::default()).unwrap();
        for end in 0..bytes.len() {
            assert_eq!(
                read(&bytes[..end], &mut Work::default()),
                Err(Failure::Malformed)
            );
            rows.push(json!({"bytes":bytes[..end]}));
        }
        let mut unknown = bytes.clone();
        unknown[26] = 255;
        assert_eq!(
            read(&unknown, &mut Work::default()),
            Err(Failure::Malformed)
        );
        rows.push(json!({"bytes":unknown}));
    }
    for got in support::page("truncated-prefixes", &rows) {
        assert_eq!(got["error"], Failure::Malformed as u8);
    }
}

#[test]
fn the_largest_payload_is_accepted_and_one_byte_more_is_refused() {
    let mut m = specimens()
        .into_iter()
        .find(|m| matches!(m.message, Message::Call { .. }))
        .unwrap();
    if let Message::Call { payload, .. } = &mut m.message {
        *payload = vec![0; MAX_PAYLOAD];
    }
    let bytes = write(&m, &mut Work::default()).unwrap();
    assert_eq!(read(&bytes, &mut Work::default()).unwrap(), m);
    if let Message::Call { payload, .. } = &mut m.message {
        payload.push(0);
    }
    assert_eq!(
        write(&m, &mut Work::default()),
        Err(Failure::PayloadTooLarge)
    );
    let sample = specimens()
        .into_iter()
        .find(|m| matches!(m.message, Message::Call { .. }))
        .unwrap();
    let got = support::page(
        "payload-limit",
        &[json!({"bytes":write(&sample,&mut Work::default()).unwrap(),"limits":true})],
    );
    assert_eq!(got[0]["largest"], MAX_PAYLOAD);
    assert_eq!(got[0]["refused"], Failure::PayloadTooLarge as u8);
}

#[test]
fn seeded_missing_failure_repair_is_refused() {
    let schema: toml::Value = include_str!("../tables/call.toml").parse().unwrap();
    let mut expected = serde_json::Map::new();
    for (index, name) in schema["enum"]["Failure"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        let fix = schema["repair"][name.as_str().unwrap()].as_str().unwrap();
        assert!(!fix.is_empty());
        assert_eq!(Failure::decode(index as u8).unwrap().fix(), fix);
        expected.insert(index.to_string(), fix.into());
    }
    let got = support::page("repairs", &[json!({"repairs":true})]);
    let expected = serde_json::Value::Object(expected);
    assert_eq!(got[0]["repairs"], expected);
    for (index, fix) in expected.as_object().unwrap() {
        let anchor = serde_json::to_string(fix).unwrap();
        let seed = support::replace_once(DEVELOPMENT_PAGE_MODULE, &anchor, "\"\"");
        let got = support::page_source(
            &format!("repair-seed-{index}"),
            &[json!({"repairs":true})],
            &seed,
        );
        assert_ne!(got[0]["repairs"], expected, "missing repair escaped");
    }
}

#[test]
fn declared_length_precedes_control_correlation_refusal() {
    let m = Frame {
        envelope: Envelope {
            version: VERSION,
            session: 7,
            generation: 3,
            correlation: 0,
        },
        message: Message::Control {
            failure: Failure::Trap,
            detail: String::new(),
        },
    };
    let mut bytes = write(&m, &mut Work::default()).unwrap();
    bytes[18] = 1;
    bytes[28..32].copy_from_slice(&((MAX_TEXT + 1) as u32).to_le_bytes());
    assert_eq!(
        read(&bytes, &mut Work::default()),
        Err(Failure::PayloadTooLarge)
    );
    assert_eq!(
        support::page("control-two-faults", &[json!({"bytes":bytes})])[0]["error"],
        Failure::PayloadTooLarge as u8
    );
}

#[test]
fn seeded_tag_validation_before_lengths_is_refused() {
    let m = Frame {
        envelope: Envelope {
            version: VERSION,
            session: 7,
            generation: 3,
            correlation: 11,
        },
        message: Message::Reply {
            failure: Failure::None,
            detail: String::new(),
            payload: vec![],
        },
    };
    let mut bytes = write(&m, &mut Work::default()).unwrap();
    bytes[27] = 255;
    bytes[28..32].copy_from_slice(&((MAX_TEXT + 1) as u32).to_le_bytes());
    assert_eq!(
        read(&bytes, &mut Work::default()),
        Err(Failure::PayloadTooLarge)
    );
    let check = r#"#[test] fn length_first() {
        let m=Frame{envelope:Envelope{version:VERSION,session:7,generation:3,correlation:11},message:Message::Reply{failure:Failure::None,detail:String::new(),payload:vec![]}};
        let mut bytes=write(&m,&mut Work::default()).unwrap();bytes[27]=255;
        bytes[28..32].copy_from_slice(&((MAX_TEXT+1)as u32).to_le_bytes());
        assert_eq!(read(&bytes,&mut Work::default()),Err(Failure::PayloadTooLarge));
    }"#;
    let good = include_str!(concat!(env!("OUT_DIR"), "/wire.rs"));
    assert!(support::rust_source("framing-order-good", good, check));
    let seed = support::replace_once(good, "preflight(input,work)?;", "");
    assert!(!support::rust_source("framing-order-seed", &seed, check));
    let rows = [json!({"bytes":bytes})];
    assert_eq!(
        support::page_source("framing-order-good", &rows, DEVELOPMENT_PAGE_MODULE)[0]["error"],
        Failure::PayloadTooLarge as u8
    );
    let seed = support::replace_once(DEVELOPMENT_PAGE_MODULE, "preflight(bytes);", "");
    assert_ne!(
        support::page_source("framing-order-seed", &rows, &seed)[0]["error"],
        Failure::PayloadTooLarge as u8
    );
}

#[test]
fn a_mutation_only_in_the_production_reader_is_refused() {
    let mut bytes = write(&specimens().remove(0), &mut Work::default()).unwrap();
    bytes.push(0);
    let rows = [json!({"bytes":bytes})];
    assert!(support::page_pair(
        "both-artifacts-good",
        &rows,
        DEVELOPMENT_PAGE_MODULE,
        PAGE_MODULE
    )
    .is_ok());
    let seed = support::replace_once(
        PAGE_MODULE,
        "if(at!==bytes.length)throw Failure.Malformed;",
        "",
    );
    assert!(
        support::page_pair(
            "production-only-seed",
            &rows,
            DEVELOPMENT_PAGE_MODULE,
            &seed
        )
        .is_err(),
        "production-only mutation escaped acceptance"
    );
}

#[test]
fn seeded_unknown_kind_extension_is_refused_by_version_one() {
    let frame = Frame {
        envelope: Envelope {
            version: VERSION,
            session: 7,
            generation: 3,
            correlation: 1,
        },
        message: Message::Cancelled {},
    };
    let mut bytes = write(&frame, &mut Work::default()).unwrap();
    bytes[26] = 255;
    let rows = [json!({"bytes":bytes,"readOnly":true})];
    assert_eq!(
        support::page("version-one-unknown-kind", &rows)[0]["error"],
        Failure::Malformed as u8
    );
    let check = r#"#[test] fn unknown_kind() {
        let frame=Frame{envelope:Envelope{version:VERSION,session:7,generation:3,correlation:1},message:Message::Cancelled{}};
        let mut bytes=write(&frame,&mut Work::default()).unwrap();bytes[26]=255;
        assert_eq!(read(&bytes,&mut Work::default()),Err(Failure::Malformed));
    }"#;
    let good = include_str!(concat!(env!("OUT_DIR"), "/wire.rs"));
    assert!(support::rust_source("unknown-kind-good", good, check));
    let seed = support::replace_once(good, "_=>bad_tag=true", "_=>bad_tag=false");
    let seed = support::replace_once(
        &seed,
        "_=>return Err(Failure::Malformed)}; let frame",
        "_=>Message::Cancelled{}}; let frame",
    );
    assert!(!support::rust_source("unknown-kind-seed", &seed, check));
    let good = DEVELOPMENT_PAGE_MODULE;
    let seed = support::replace_once(good, "default:badTag=true;", "default:badTag=false;");
    let seed = support::replace_once(
        &seed,
        "const spec=layout[m.kind]; if(!spec)",
        "const spec=layout[m.kind]??{fields:[],zero_correlation:false}; if(!spec)",
    );
    assert_ne!(
        support::page_source("unknown-kind-seed", &rows, &seed)[0]["error"],
        Failure::Malformed as u8
    );
}
